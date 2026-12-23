//! Isolated, offscreen wgpu pass. The device and all staging resources live on the
//! scene worker. GPUI only sees a completed RenderImage, never a GPU queue wait.
use super::{Projection, Quad, Request, World, animals::Animals};
use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use wgpu::{self as gpu, util::DeviceExt as _};

const FORMAT: gpu::TextureFormat = gpu::TextureFormat::Rgba8Unorm;
const DEPTH: gpu::TextureFormat = gpu::TextureFormat::Depth24Plus;
const SAMPLES: u32 = 4;
const MAX_BOX_FACES: usize = 1536;
const STRIDE: u64 = size_of::<Quad>() as u64;

fn buffer(device: &gpu::Device, size: u64, usage: gpu::BufferUsages) -> gpu::Buffer {
    device.create_buffer(&gpu::BufferDescriptor {
        label: None,
        size,
        usage,
        mapped_at_creation: false,
    })
}

fn pipeline(
    device: &gpu::Device,
    shader: &gpu::ShaderModule,
    vertex: &str,
    fragment: &str,
    composite: bool,
) -> gpu::RenderPipeline {
    let particles = vertex == "particles";
    let attributes = gpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3,
        4 => Float32x4, 5 => Float32x4
    ];
    let layout = [Some(gpu::VertexBufferLayout {
        array_stride: STRIDE,
        step_mode: gpu::VertexStepMode::Instance,
        attributes: &attributes,
    })];

    device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
        label: Some(vertex),
        layout: None,
        vertex: gpu::VertexState {
            module: shader,
            entry_point: Some(vertex),
            buffers: if vertex == "terrain" { &layout } else { &[] },
            compilation_options: Default::default(),
        },
        primitive: gpu::PrimitiveState {
            topology: gpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: (!composite).then_some(gpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(!particles),
            depth_compare: Some(gpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: gpu::MultisampleState {
            count: if composite { 1 } else { SAMPLES },
            ..Default::default()
        },
        fragment: Some(gpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            targets: &[Some(gpu::ColorTargetState {
                format: FORMAT,
                blend: particles.then_some(gpu::BlendState::ALPHA_BLENDING),
                write_mask: gpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn group(
    device: &gpu::Device,
    pipeline: &gpu::RenderPipeline,
    bindings: [gpu::BindingResource<'_>; 4],
) -> gpu::BindGroup {
    let mut index = 0;
    let entries = bindings.map(|resource| {
        let binding = index;
        index += 1;
        gpu::BindGroupEntry { binding, resource }
    });
    device.create_bind_group(&gpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

struct Mesh {
    island: Option<super::generator::Island>,
    heights: Box<[u8]>,
    quads: gpu::Buffer,
    faces: u32,
    terrain: gpu::BindGroup,
    particles: gpu::BindGroup,
}

struct Targets {
    snapshot: bool,
    size: [u32; 2],
    samples: [u32; 2],
    row: u32,
    color: gpu::TextureView,
    resolved: gpu::TextureView,
    depth: gpu::TextureView,
    output: gpu::Texture,
    previous: gpu::Texture,
    blit: gpu::BindGroup,
    staging: gpu::Buffer,
}

pub struct Renderer {
    device: gpu::Device,
    queue: gpu::Queue,
    failed: Arc<AtomicBool>,
    terrain: gpu::RenderPipeline,
    particles: gpu::RenderPipeline,
    composite: gpu::RenderPipeline,
    plants: gpu::TextureView,
    nearest: gpu::Sampler,
    bilinear: gpu::Sampler,
    uniforms: gpu::Buffer,
    composition: gpu::Buffer,
    animals: gpu::Buffer,
    joints: Vec<Quad>,
    meshes: Vec<(World, Mesh)>,
    world: Option<World>,
    targets: Option<Targets>,
}

impl Renderer {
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

        let scope = device.push_error_scope(gpu::ErrorFilter::Validation);
        let main = device.create_shader_module(gpu::include_wgsl!("scene.wgsl"));
        let post = device.create_shader_module(gpu::include_wgsl!("composite.wgsl"));
        let terrain = pipeline(&device, &main, "terrain", "shade", false);
        let particles = pipeline(&device, &main, "particles", "shade", false);
        let composite = pipeline(&device, &post, "fullscreen", "resolve", true);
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
                },
                gpu::util::TextureDataOrder::LayerMajor,
                include_bytes!("../../assets/flora.rgba"),
            )
            .create_view(&Default::default());

        let usage = gpu::BufferUsages::UNIFORM | gpu::BufferUsages::COPY_DST;
        let uniforms = buffer(&device, super::PARAMS as u64 * 16, usage);
        let composition = buffer(&device, 3 * 16, usage);
        let animals = buffer(
            &device,
            MAX_BOX_FACES as u64 * STRIDE,
            gpu::BufferUsages::VERTEX | gpu::BufferUsages::COPY_DST,
        );

        log::debug!("Home landscape: {} {:?}", info.name, info.backend);
        Ok(Self {
            device,
            queue,
            failed,
            terrain,
            particles,
            composite,
            plants,
            nearest,
            bilinear,
            uniforms,
            composition,
            animals,
            joints: Vec::with_capacity(MAX_BOX_FACES),
            meshes: Vec::new(),
            world: None,
            targets: None,
        })
    }

    fn load(&self, world: World) -> Result<Mesh> {
        if let World::Island { seed, biome } = world {
            let field = super::generator::field(seed, biome);
            ensure!(!field.faces.is_empty(), "Island face budget exceeded");
            let (island, quads, roots, heights) = field.geometry(seed, biome);
            return self.upload(heights, &roots, bytemuck::cast_slice(&quads), Some(island));
        }

        let mut bytes = Vec::with_capacity(1_400_000);
        GzDecoder::new(world.mesh())
            .take(2 << 20)
            .read_to_end(&mut bytes)?;
        let data = bytes
            .get(36 * 36 + 288 * 288..)
            .context("Missing terrain")?;
        let (heights, rest) = bytes.split_at(36 * 36);
        self.upload(heights.into(), &rest[..288 * 288], data, None)
    }

    fn upload(
        &self,
        heights: Box<[u8]>,
        shadow: &[u8],
        data: &[u8],
        island: Option<super::generator::Island>,
    ) -> Result<Mesh> {
        let faces = data.len() as u32 / STRIDE as u32;
        ensure!(faces > 0 && data.len().is_multiple_of(STRIDE as usize));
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
                },
                gpu::util::TextureDataOrder::LayerMajor,
                shadow,
            )
            .create_view(&Default::default());
        let bind = |pipeline: &gpu::RenderPipeline| {
            group(
                &self.device,
                pipeline,
                [
                    self.uniforms.as_entire_binding(),
                    gpu::BindingResource::TextureView(&self.plants),
                    gpu::BindingResource::TextureView(&roots),
                    gpu::BindingResource::Sampler(&self.nearest),
                ],
            )
        };

        let quads = self
            .device
            .create_buffer_init(&gpu::util::BufferInitDescriptor {
                label: Some("Baked voxel faces"),
                contents: data,
                usage: gpu::BufferUsages::VERTEX,
            });

        Ok(Mesh {
            heights,
            island,
            quads,
            faces,
            terrain: bind(&self.terrain),
            particles: bind(&self.particles),
        })
    }

    fn resize(&self, [width, height]: [u32; 2], samples: [u32; 2]) -> Targets {
        use gpu::TextureUsages as U;
        let device = &self.device;
        let size = gpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let source = gpu::Extent3d {
            width: samples[0],
            height: samples[1],
            ..size
        };
        let make = |size, format, sample_count, usage| {
            device.create_texture(&gpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count,
                dimension: gpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let view = |texture: gpu::Texture| texture.create_view(&Default::default());
        let color = view(make(source, FORMAT, SAMPLES, U::RENDER_ATTACHMENT));
        let depth = view(make(source, DEPTH, SAMPLES, U::RENDER_ATTACHMENT));
        let resolved = view(make(
            source,
            FORMAT,
            1,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        ));
        let output = make(size, FORMAT, 1, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let previous = make(size, FORMAT, 1, U::TEXTURE_BINDING | U::COPY_DST);
        let blit = group(
            device,
            &self.composite,
            [
                gpu::BindingResource::TextureView(&resolved),
                gpu::BindingResource::TextureView(&previous.create_view(&Default::default())),
                gpu::BindingResource::Sampler(&self.bilinear),
                self.composition.as_entire_binding(),
            ],
        );
        let row = (width * 4).next_multiple_of(gpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = buffer(
            device,
            u64::from(row) * u64::from(height),
            gpu::BufferUsages::MAP_READ | gpu::BufferUsages::COPY_DST,
        );

        Targets {
            snapshot: false,
            size: [width, height],
            samples,
            row,
            color,
            depth,
            resolved,
            output,
            previous,
            blit,
            staging,
        }
    }

    pub fn render(&mut self, request: Request) -> Result<(Vec<u8>, Projection)> {
        ensure!(!self.failed.load(Ordering::Relaxed), "Scene device lost");
        let samples = request.samples();
        let resized = self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != request.size || t.samples != samples);
        let changed = self.world.is_some_and(|world| world != request.world);

        if resized {
            self.targets = Some(self.resize(request.size, samples));
        }
        if self.world != Some(request.world) {
            let mesh = if let Some(i) = self.meshes.iter().position(|(w, _)| *w == request.world) {
                self.meshes.remove(i).1
            } else {
                self.load(request.world)?
            };

            self.meshes.insert(0, (request.world, mesh));
            self.meshes.truncate(3);
        }
        self.world = Some(request.world);

        let t = self.targets.as_mut().unwrap();
        if changed {
            t.snapshot = !resized && request.enter < 0.7;
        }

        let mesh = &self.meshes[0].1;
        let pose = if let Some(island) = &mesh.island {
            let phase = 1. - request.enter;
            island.colony.draw(
                request.time,
                request.camera.yaw + 0.62 * phase,
                request.camera.tilt + 0.09 * phase,
                &mut self.joints,
            )
        } else {
            Animals {
                quads: &mut self.joints,
                world: request.world,
                time: request.time,
            }
            .pose(request.camera.weights.iter().sum())
        };
        ensure!(self.joints.len() <= MAX_BOX_FACES);
        let mut projection = request.project(pose, &mesh.heights, mesh.island.as_ref());
        if !t.snapshot {
            projection.composition[0] = 1.;
        }

        self.queue
            .write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&projection.params));
        self.queue.write_buffer(
            &self.composition,
            0,
            bytemuck::cast_slice(&projection.composition),
        );
        self.queue
            .write_buffer(&self.animals, 0, bytemuck::cast_slice(&self.joints));

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let size = t.output.size();
        if changed && t.snapshot {
            encoder.copy_texture_to_texture(
                t.output.as_image_copy(),
                t.previous.as_image_copy(),
                size,
            );
        }
        {
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("Landscape"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &t.color,
                    resolve_target: Some(&t.resolved),
                    ops: gpu::Operations {
                        load: gpu::LoadOp::Clear(gpu::Color::TRANSPARENT),
                        store: gpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(gpu::Operations {
                        load: gpu::LoadOp::Clear(1.),
                        store: gpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.terrain);
            pass.set_bind_group(0, &mesh.terrain, &[]);
            pass.set_vertex_buffer(0, mesh.quads.slice(..));
            pass.draw(0..4, 0..mesh.faces);
            pass.set_vertex_buffer(0, self.animals.slice(..));
            pass.draw(0..4, 0..self.joints.len() as u32);
            pass.set_pipeline(&self.particles);
            pass.set_bind_group(0, &mesh.particles, &[]);
            let count = match request.world {
                World::Island { biome, .. } => {
                    [150, 228, 126, 179, 164, 142][usize::from(biome % 6)]
                }
                world => [105, 196, 77, 130, 122][world.index()],
            };
            pass.draw(0..4, 0..count);
        }
        {
            let output = t.output.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("Landscape composite"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &output,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: gpu::LoadOp::Clear(gpu::Color::TRANSPARENT),
                        store: gpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.composite);
            pass.set_bind_group(0, &t.blit, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            t.output.as_image_copy(),
            gpu::TexelCopyBufferInfo {
                buffer: &t.staging,
                layout: gpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(t.row),
                    rows_per_image: None,
                },
            },
            size,
        );
        let submission = self.queue.submit([encoder.finish()]);
        let slice = t.staging.slice(..);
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
        let stride = size.width as usize * 4;
        let mut bytes = Vec::with_capacity(stride * size.height as usize);

        for row in pixels.chunks_exact(t.row as usize) {
            bytes.extend_from_slice(&row[..stride]);
        }
        drop(pixels);
        t.staging.unmap();
        Ok((bytes, projection))
    }
}
