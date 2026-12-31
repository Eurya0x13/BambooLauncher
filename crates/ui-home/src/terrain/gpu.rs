//! Offscreen wgpu pass for the 3D island. Uses GPUI's shared wgpu device with
//! zero-copy external textures when available, falling back to an isolated
//! device and CPU readback on non-wgpu platforms and headless tests.
mod pass;
mod pipeline;
#[cfg(test)]
mod tests;
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
mod zero_copy;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use wgpu::{self as gpu, util::DeviceExt as _};

#[cfg(test)]
use super::Framing;
use super::regions::{Rect, Regions};
use super::{Projection, Quad, Request, World, animals::WorldBrain};

use pass::Targets;
#[cfg(test)]
use pipeline::upload_bucket;
use pipeline::{
    GpuQuad, Mesh, PreparedMesh, STRIDE, ScenePipelines, buffer, group, group_with_layout,
    pipeline, scene_bind_layout,
};
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
pub(crate) use zero_copy::GpuSurface;
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
use zero_copy::SharedGpu;

const FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba8Unorm;
const DEPTH: gpu::TextureFormat = gpu::TextureFormat::Depth16Unorm;
const SAMPLES: u32 = 4;
const MAX_BOX_FACES: usize = 1536;

pub(crate) struct Output {
    pub images: Vec<(Rect, Vec<u8>)>,
    pub hidden: Vec<Rect>,
    pub projection: Projection,
}

pub struct Renderer {
    device: Arc<gpu::Device>,
    queue: Arc<gpu::Queue>,
    failed: Arc<AtomicBool>,
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    shared: Option<SharedGpu>,
    scene_layout: gpu::BindGroupLayout,
    msaa4: ScenePipelines,
    single: ScenePipelines,
    composite: gpu::RenderPipeline,
    plants: gpu::TextureView,
    placeholder: gpu::TextureView,
    nearest: gpu::Sampler,
    bilinear: gpu::Sampler,
    uniforms: gpu::Buffer,
    composition: gpu::Buffer,
    animals: gpu::Buffer,
    #[cfg(not(target_os = "android"))]
    uploads: Option<gpu::util::StagingBelt>,
    joints: Vec<Quad>,
    packed_joints: Vec<GpuQuad>,
    brain: WorldBrain,
    meshes: Vec<(World, Mesh)>,
    world: Option<World>,
    #[cfg(not(target_os = "android"))]
    viewport: [i32; 2],
    scratch: Option<([u32; 2], u32, Option<gpu::TextureView>, gpu::TextureView)>,
    targets: Vec<Targets>,
}

impl Renderer {
    pub(crate) fn trim(&mut self) {
        // The active mesh is always at the front. Displayed zero-copy surfaces
        // stay alive through PieceImage even after we release the target pool.
        self.meshes.truncate(1);
        self.targets.clear();
        self.scratch = None;
    }

    pub(crate) fn new_for_world(world: World) -> Result<Self> {
        if !std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
            return Self::new();
        }

        // Only the first mesh overlaps device and pipeline setup. All GPU resources
        // stay on the scene worker, including upload and destruction on failure.
        std::thread::scope(|scope| {
            let Ok(job) = std::thread::Builder::new()
                .name("bamboo-mesh".into())
                .spawn_scoped(scope, move || PreparedMesh::new(world))
            else {
                return Self::new();
            };

            let renderer = Self::new();
            let prepared = job
                .join()
                .map_err(|_| anyhow::anyhow!("Mesh worker panicked"))?;
            let mut renderer = renderer?;
            let mesh = renderer.upload(prepared?);
            renderer.meshes.push((world, mesh));

            // Leave world unset until render receives the first animation time.
            Ok(renderer)
        })
    }

    pub fn new() -> Result<Self> {
        let instance = gpu::Instance::new(gpu::InstanceDescriptor {
            backends: gpu::Backends::PRIMARY,
            ..gpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&gpu::RequestAdapterOptions {
            power_preference: gpu::PowerPreference::LowPower,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        ensure!(
            info.device_type != gpu::DeviceType::Cpu,
            "software rendering"
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&gpu::DeviceDescriptor {
            label: Some("Bamboo landscape"),
            memory_hints: gpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;

        let failed = Arc::new(AtomicBool::new(false));
        let signal = failed.clone();
        device.set_device_lost_callback(move |_, _| signal.store(true, Ordering::Relaxed));
        let signal = failed.clone();
        device.on_uncaptured_error(Arc::new(move |error| {
            signal.store(true, Ordering::Relaxed);
            log::warn!("Home landscape: {error}");
        }));

        Self::from_device(
            Arc::new(device),
            Arc::new(queue),
            failed,
            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            None,
            &info.name,
            info.backend,
        )
    }

    fn from_device(
        device: Arc<gpu::Device>,
        queue: Arc<gpu::Queue>,
        failed: Arc<AtomicBool>,
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
        shared: Option<SharedGpu>,
        adapter_name: &str,
        backend: gpu::Backend,
    ) -> Result<Self> {
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
        let zero_copy = shared.is_some();
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "freebsd")))]
        let zero_copy = false;

        let scope = device.push_error_scope(gpu::ErrorFilter::Validation);
        let scene_layout = scene_bind_layout(&device);
        let shared_layout = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: Some("Landscape layout"),
            bind_group_layouts: &[Some(&scene_layout)],
            immediate_size: 0,
        });
        let main = device.create_shader_module(gpu::include_wgsl!("scene.wgsl"));
        let post = device.create_shader_module(gpu::include_wgsl!("composite.wgsl"));
        let msaa4 = ScenePipelines::new(&device, &shared_layout, &main, SAMPLES);
        let single = ScenePipelines::new(&device, &shared_layout, &main, 1);
        let entry = if zero_copy { "resolve_rgba" } else { "resolve" };
        let composite = pipeline(&device, None, &post, "fullscreen", entry, true, 1);
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }

        let nearest = device.create_sampler(&Default::default());
        let bilinear = device.create_sampler(&gpu::SamplerDescriptor {
            mag_filter: gpu::FilterMode::Linear,
            min_filter: gpu::FilterMode::Linear,
            ..Default::default()
        });
        let plants = device
            .create_texture_with_data(
                &queue,
                &gpu::TextureDescriptor {
                    label: Some("Bamboo foliage"),
                    size: gpu::Extent3d {
                        width: 16,
                        height: 16,
                        depth_or_array_layers: 13,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: gpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                gpu::util::TextureDataOrder::LayerMajor,
                include_bytes!("../../assets/flora.rgba"),
            )
            .create_view(&Default::default());
        let placeholder = device
            .create_texture(&gpu::TextureDescriptor {
                label: Some("Landscape placeholder"),
                size: gpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: gpu::TextureDimension::D2,
                format: FORMAT,
                usage: gpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());

        let usage = gpu::BufferUsages::UNIFORM | gpu::BufferUsages::COPY_DST;
        let uniforms = buffer(&device, super::PARAMS as u64 * 16, usage);
        let composition = buffer(&device, 4 * 16, usage);
        let animals = buffer(
            &device,
            MAX_BOX_FACES as u64 * STRIDE,
            gpu::BufferUsages::VERTEX | gpu::BufferUsages::COPY_DST,
        );
        #[cfg(not(target_os = "android"))]
        let uploads = (!zero_copy).then(|| {
            gpu::util::StagingBelt::new(
                (*device).clone(),
                uniforms.size().next_multiple_of(gpu::MAP_ALIGNMENT)
                    + composition.size().next_multiple_of(gpu::MAP_ALIGNMENT)
                    + animals.size(),
            )
        });

        log::debug!("Home landscape: {adapter_name} {backend:?} (zero_copy={zero_copy})");
        Ok(Self {
            device,
            queue,
            failed,
            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            shared,
            scene_layout,
            msaa4,
            single,
            composite,
            plants,
            placeholder,
            nearest,
            bilinear,
            uniforms,
            composition,
            animals,
            #[cfg(not(target_os = "android"))]
            uploads,
            joints: Vec::with_capacity(MAX_BOX_FACES),
            packed_joints: Vec::with_capacity(MAX_BOX_FACES),
            brain: WorldBrain::step_deterministic(0, 0.),
            meshes: Vec::new(),
            world: None,
            #[cfg(not(target_os = "android"))]
            viewport: [0; 2],
            scratch: None,
            targets: Vec::with_capacity(2),
        })
    }
}

impl Renderer {
    fn upload(&self, prepared: PreparedMesh) -> Mesh {
        let PreparedMesh {
            porch,
            light,
            heights,
            shadow,
            island,
            bounds,
            ordered,
            ranges,
        } = prepared;

        let roots = self
            .device
            .create_texture_with_data(
                &self.queue,
                &gpu::TextureDescriptor {
                    label: Some("Foliage contact shadows"),
                    size: gpu::Extent3d {
                        width: 288,
                        height: 288,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format: if island.is_some() {
                        gpu::TextureFormat::Rg8Unorm
                    } else {
                        gpu::TextureFormat::R8Unorm
                    },
                    usage: gpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                gpu::util::TextureDataOrder::LayerMajor,
                &shadow,
            )
            .create_view(&Default::default());
        let bindings = group_with_layout(
            &self.device,
            &self.scene_layout,
            [
                self.uniforms.as_entire_binding(),
                gpu::BindingResource::TextureView(&self.plants),
                gpu::BindingResource::TextureView(&roots),
                gpu::BindingResource::Sampler(&self.nearest),
            ],
        );

        let quads = self
            .device
            .create_buffer_init(&gpu::util::BufferInitDescriptor {
                label: Some("Baked voxel faces"),
                contents: &ordered,
                usage: gpu::BufferUsages::VERTEX,
            });

        Mesh {
            market: None,
            porch,
            cave_lights: island.as_ref().map_or([[0.; 4]; 2], |i| i.cave_lights),
            light,
            heights,
            bounds,
            island,
            quads,
            opaque_buckets: std::array::from_fn(|i| ranges[i].clone()),
            foliage: ranges[7].clone(),
            bindings,
        }
    }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn set_viewport(&mut self, viewport: [i32; 2]) {
        // A gesture changes the scene resolution without resizing the window.
        if self.viewport != viewport {
            self.targets.clear();
            self.scratch = None;
            self.viewport = viewport;
        }
    }

    pub(crate) fn render(&mut self, mut request: Request) -> Result<Output> {
        let samples = request.samples();
        let (changed, sample_count, projection) = self.prepare_frame(&mut request, samples)?;
        self.render_prepared(request, samples, changed, sample_count, projection)
    }

    fn render_prepared(
        &mut self,
        request: Request,
        samples: [u32; 2],
        changed: bool,
        sample_count: u32,
        projection: Projection,
    ) -> Result<Output> {
        let regions = Regions::new(request.size, request.panels);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let writes: [(&gpu::Buffer, &[u8]); 3] = [
            (&self.uniforms, bytemuck::cast_slice(&projection.params)),
            (
                &self.composition,
                bytemuck::cast_slice(&projection.composition),
            ),
            (&self.animals, bytemuck::cast_slice(&self.packed_joints)),
        ];

        for (buffer, data) in writes {
            #[cfg(target_os = "android")]
            self.queue.write_buffer(buffer, 0, data);

            #[cfg(not(target_os = "android"))]
            if let Some(uploads) = &mut self.uploads {
                if let Some(size) = gpu::BufferSize::new(data.len() as u64) {
                    uploads
                        .write_buffer(&mut encoder, buffer, 0, size)
                        .copy_from_slice(data);
                }
            } else {
                self.queue.write_buffer(buffer, 0, data);
            }
        }

        // Readback waits for this submission, so the same chunk can serve the next frame.
        #[cfg(not(target_os = "android"))]
        if let Some(uploads) = &mut self.uploads {
            uploads.finish_and_recall_on_submit(&encoder);
        }

        let size = {
            let t = &mut self.targets[0];
            let rb = t.readback.as_mut().expect("readback target");
            let size = rb.output.size();
            if changed && t.snapshot {
                let previous = rb.previous.get_or_insert_with(|| {
                    let texture = self.device.create_texture(&gpu::TextureDescriptor {
                        label: None,
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: gpu::TextureDimension::D2,
                        format: FORMAT,
                        usage: gpu::TextureUsages::TEXTURE_BINDING | gpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    t.blit = group(
                        &self.device,
                        &self.composite,
                        [
                            gpu::BindingResource::TextureView(&t.resolved),
                            gpu::BindingResource::TextureView(
                                &texture.create_view(&Default::default()),
                            ),
                            gpu::BindingResource::Sampler(&self.bilinear),
                            self.composition.as_entire_binding(),
                        ],
                    );
                    texture
                });
                encoder.copy_texture_to_texture(
                    rb.output.as_image_copy(),
                    previous.as_image_copy(),
                    size,
                );
            }
            size
        };

        let output_view = self.targets[0]
            .readback
            .as_ref()
            .expect("readback target")
            .output_view
            .clone();
        self.encode_passes(
            &mut encoder,
            &output_view,
            &regions,
            &request,
            samples,
            sample_count,
            &projection,
            false,
        );

        let rb = self.targets[0].readback.as_ref().expect("readback target");
        // Keep the original pitch, but transfer only the visible rectangles.
        for &[x, y, width, height] in &regions.visible {
            let mut source = rb.output.as_image_copy();
            source.origin = gpu::Origin3d { x, y, z: 0 };
            encoder.copy_texture_to_buffer(
                source,
                gpu::TexelCopyBufferInfo {
                    buffer: &rb.staging,
                    layout: gpu::TexelCopyBufferLayout {
                        offset: u64::from(y * rb.row + x * 4),
                        bytes_per_row: Some(rb.row),
                        rows_per_image: None,
                    },
                },
                gpu::Extent3d {
                    width,
                    height,
                    ..size
                },
            );
        }
        let submission = self
            .queue
            .submit([encoder.finish()])
            .context("landscape readback submission did not start")?;
        let slice = rb
            .staging
            .slice(..u64::from(rb.row) * u64::from(size.height));
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        slice.map_async(gpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(gpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(3)),
        })?;
        rx.try_recv()??;
        let pixels = slice.get_mapped_range()?;
        let mut images = Vec::with_capacity(regions.visible.len());
        let row_bytes = rb.row as usize;
        for rect @ [x, y, w, h] in regions.visible {
            let stride = w as usize * 4;
            let height = h as usize;
            let total = stride * height;
            let start = (y * rb.row + x * 4) as usize;
            let mut bytes = Vec::with_capacity(total);
            if stride == row_bytes {
                bytes.extend_from_slice(&pixels[start..start + total]);
            } else {
                // SAFETY: every byte in 0..total is initialized once from in-bounds staging rows.
                let dst = bytes.spare_capacity_mut().as_mut_ptr().cast::<u8>();
                let src_base = pixels[start..].as_ptr();
                unsafe {
                    for row in 0..height {
                        std::ptr::copy_nonoverlapping(
                            src_base.add(row * row_bytes),
                            dst.add(row * stride),
                            stride,
                        );
                    }
                    bytes.set_len(total);
                }
            }
            images.push((rect, bytes));
        }
        drop(pixels);
        rb.staging.unmap();
        Ok(Output {
            images,
            hidden: regions.hidden,
            projection,
        })
    }
}
