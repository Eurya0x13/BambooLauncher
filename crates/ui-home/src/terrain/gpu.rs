//! Isolated, offscreen wgpu pass. The device and all staging resources live on the
//! scene worker. GPUI only sees a completed RenderImage, never a GPU queue wait.
use super::lighting::LightField;
use super::regions::{Rect, Regions};
use super::{
    Framing, Projection, Quad, Request, World,
    animals::{Animals, WorldBrain},
};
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

fn scene_bind_layout(device: &gpu::Device) -> gpu::BindGroupLayout {
    let all = gpu::ShaderStages::VERTEX_FRAGMENT;
    let frag = gpu::ShaderStages::FRAGMENT;
    device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
        label: Some("Landscape bindings"),
        entries: &[
            gpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: all,
                ty: gpu::BindingType::Buffer {
                    ty: gpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            gpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: frag,
                ty: gpu::BindingType::Texture {
                    sample_type: gpu::TextureSampleType::Float { filterable: false },
                    view_dimension: gpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            gpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: frag,
                ty: gpu::BindingType::Texture {
                    sample_type: gpu::TextureSampleType::Float { filterable: false },
                    view_dimension: gpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            gpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: frag,
                ty: gpu::BindingType::Sampler(gpu::SamplerBindingType::NonFiltering),
                count: None,
            },
        ],
    })
}

fn pipeline(
    device: &gpu::Device,
    pipeline_layout: Option<&gpu::PipelineLayout>,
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
        label: Some(fragment),
        layout: pipeline_layout,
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

fn group_with_layout(
    device: &gpu::Device,
    layout: &gpu::BindGroupLayout,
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
        layout,
        entries: &entries,
    })
}

fn group(
    device: &gpu::Device,
    pipeline: &gpu::RenderPipeline,
    bindings: [gpu::BindingResource<'_>; 4],
) -> gpu::BindGroup {
    group_with_layout(device, &pipeline.get_bind_group_layout(0), bindings)
}

struct PreparedMesh {
    porch: Option<super::lodge::Porch>,
    light: Box<LightField>,
    heights: Box<[u8]>,
    shadow: Vec<u8>,
    island: Option<super::generator::Island>,
    ordered: Vec<u8>,
    ranges: [std::ops::Range<u32>; 8],
}

struct Mesh {
    porch: Option<super::lodge::Porch>,
    light: Box<LightField>,
    cave_lights: [[f32; 4]; 2],
    island: Option<super::generator::Island>,
    heights: Box<[u8]>,
    quads: gpu::Buffer,
    /// Face codes index the ranges directly. -Z (4) stays empty, 6 is unculled.
    opaque_buckets: [std::ops::Range<u32>; 7],
    foliage: std::ops::Range<u32>,
    bindings: gpu::BindGroup,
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
    output_view: gpu::TextureView,
    previous: gpu::Texture,
    blit: gpu::BindGroup,
    staging: gpu::Buffer,
}

pub(crate) struct Output {
    pub images: Vec<(Rect, Vec<u8>)>,
    pub hidden: Vec<Rect>,
    pub projection: Projection,
}

pub struct Renderer {
    device: gpu::Device,
    queue: gpu::Queue,
    failed: Arc<AtomicBool>,
    scene_layout: gpu::BindGroupLayout,
    mask: gpu::RenderPipeline,
    terrain: gpu::RenderPipeline,
    foliage: gpu::RenderPipeline,
    particles: gpu::RenderPipeline,
    composite: gpu::RenderPipeline,
    plants: gpu::TextureView,
    nearest: gpu::Sampler,
    bilinear: gpu::Sampler,
    uniforms: gpu::Buffer,
    composition: gpu::Buffer,
    animals: gpu::Buffer,
    #[cfg(not(target_os = "android"))]
    uploads: gpu::util::StagingBelt,
    joints: Vec<Quad>,
    brain: WorldBrain,
    meshes: Vec<(World, Mesh)>,
    world: Option<World>,
    #[cfg(not(target_os = "android"))]
    viewport: [i32; 2],
    targets: Vec<Targets>,
}

impl Renderer {
    pub(crate) fn new_for_world(world: World) -> Result<Self> {
        if cfg!(target_os = "android")
            || !std::thread::available_parallelism().is_ok_and(|n| n.get() > 1)
        {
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

        let scope = device.push_error_scope(gpu::ErrorFilter::Validation);
        let scene_layout = scene_bind_layout(&device);
        let shared = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: Some("Landscape layout"),
            bind_group_layouts: &[Some(&scene_layout)],
            immediate_size: 0,
        });
        let main = device.create_shader_module(gpu::include_wgsl!("scene.wgsl"));
        let post = device.create_shader_module(gpu::include_wgsl!("composite.wgsl"));
        let terrain = pipeline(
            &device,
            Some(&shared),
            &main,
            "terrain",
            "shade_opaque",
            false,
        );
        let foliage = pipeline(
            &device,
            Some(&shared),
            &main,
            "terrain",
            "shade_foliage",
            false,
        );
        let particles = pipeline(
            &device,
            Some(&shared),
            &main,
            "particles",
            "shade_particle",
            false,
        );
        let mask = pipeline(&device, None, &main, "panel_mask", "panel_clear", false);
        let composite = pipeline(&device, None, &post, "fullscreen", "resolve", true);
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
        let composition = buffer(&device, 4 * 16, usage);
        let animals = buffer(
            &device,
            MAX_BOX_FACES as u64 * STRIDE,
            gpu::BufferUsages::VERTEX | gpu::BufferUsages::COPY_DST,
        );
        #[cfg(not(target_os = "android"))]
        let uploads = gpu::util::StagingBelt::new(
            device.clone(),
            uniforms.size().next_multiple_of(gpu::MAP_ALIGNMENT)
                + composition.size().next_multiple_of(gpu::MAP_ALIGNMENT)
                + animals.size(),
        );

        log::debug!("Home landscape: {} {:?}", info.name, info.backend);
        Ok(Self {
            device,
            queue,
            failed,
            scene_layout,
            mask,
            terrain,
            foliage,
            particles,
            composite,
            plants,
            nearest,
            bilinear,
            uniforms,
            composition,
            animals,
            #[cfg(not(target_os = "android"))]
            uploads,
            joints: Vec::with_capacity(MAX_BOX_FACES),
            brain: WorldBrain::step_deterministic(0, 0.),
            meshes: Vec::new(),
            world: None,
            #[cfg(not(target_os = "android"))]
            viewport: [0; 2],
            targets: Vec::with_capacity(2),
        })
    }
}

fn upload_bucket(quad: &Quad) -> Option<usize> {
    let code = quad[3] as i32;
    if code / 8 >= 24 {
        return Some(7);
    }

    let face = code % 8;
    let u = [quad[4], quad[5], quad[6]];
    let v = [quad[7], quad[8], quad[9]];
    let cross = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let axis = (face / 2) as usize;
    let aligned = (0..6).contains(&face)
        && cross[axis] > 0.
        && (cross[0].abs() + cross[1].abs() + cross[2].abs() - cross[axis]).abs() < 1e-3;
    // All terrain cameras look down. Rotated props can still use the same
    // material face code, so only omit faces previously culled as aligned -Z.
    if !aligned {
        Some(6)
    } else if face == 4 {
        None
    } else {
        Some(face as usize)
    }
}

impl PreparedMesh {
    fn new(world: World) -> Result<Self> {
        let (island, porch, quads, shadow, heights, light) =
            if let World::Island { seed, biome } = world {
                let field = super::generator::field(seed, biome);
                ensure!(!field.faces.is_empty(), "Island face budget exceeded");

                let porch = Some(field.porch);
                let (island, quads, roots, heights, light) = field.geometry(seed, biome);
                (Some(island), porch, quads, roots, heights, light)
            } else {
                let mut decoder = GzDecoder::new(world.mesh()).take(2 << 20);
                let mut heights = vec![0; 36 * 36].into_boxed_slice();
                let mut shadow = vec![0; 288 * 288];
                decoder
                    .read_exact(&mut heights)
                    .context("Missing terrain")?;
                decoder.read_exact(&mut shadow).context("Missing terrain")?;

                let mut bytes = Vec::with_capacity(1_400_000);
                decoder.read_to_end(&mut bytes)?;
                let quads = bytemuck::try_cast_slice(&bytes)
                    .map_err(|_| anyhow::anyhow!("Invalid mesh"))?;
                let light = LightField::from_quads(quads);
                let mut quads = quads.to_vec();
                super::dress::furnish(world, &light, &mut quads, None);
                let porch = Some(super::lodge::presets::refit(world, &mut quads, &light));
                (None, porch, quads, shadow, heights, light)
            };

        ensure!(!quads.is_empty());
        let mut buckets: [Vec<u8>; 8] = std::array::from_fn(|_| Vec::new());

        for quad in &quads {
            if let Some(bucket) = upload_bucket(quad) {
                buckets[bucket].extend_from_slice(bytemuck::bytes_of(quad));
            }
        }

        let mut ordered = Vec::with_capacity(buckets.iter().map(Vec::len).sum());
        let mut ranges: [std::ops::Range<u32>; 8] = std::array::from_fn(|_| 0..0);
        let mut cursor = 0u32;
        for (i, group_bytes) in buckets.into_iter().enumerate() {
            let count = (group_bytes.len() / STRIDE as usize) as u32;
            ordered.extend_from_slice(&group_bytes);
            ranges[i] = cursor..cursor + count;
            cursor += count;
        }

        Ok(Self {
            porch,
            light: Box::new(light),
            heights,
            shadow,
            island,
            ordered,
            ranges,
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
            porch,
            cave_lights: island.as_ref().map_or([[0.; 4]; 2], |i| i.cave_lights),
            light,
            heights,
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
            self.viewport = viewport;
        }
    }

    fn resize(&mut self, [width, height]: [u32; 2], samples: [u32; 2]) -> Targets {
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
        let output_view = output.create_view(&Default::default());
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
        let bytes = u64::from(row) * u64::from(height);
        let allocate = || {
            buffer(
                device,
                bytes,
                gpu::BufferUsages::MAP_READ | gpu::BufferUsages::COPY_DST,
            )
        };

        // The worker unmaps each readback before rendering the next frame.
        let staging = if !cfg!(target_os = "android")
            && let Some(other) = self.targets.first_mut()
        {
            if other.staging.size() < bytes {
                other.staging = allocate();
            }

            other.staging.clone()
        } else {
            allocate()
        };

        Targets {
            snapshot: false,
            size: [width, height],
            samples,
            row,
            color,
            depth,
            resolved,
            output,
            output_view,
            previous,
            blit,
            staging,
        }
    }

    pub(crate) fn render(&mut self, mut request: Request) -> Result<Output> {
        ensure!(!self.failed.load(Ordering::Relaxed), "Scene device lost");
        let samples = request.samples();
        // Supersampled views need neighboring pixels across each edge.
        let panels = if samples == request.size {
            request.panels
        } else {
            [None; 2]
        };
        let regions = Regions::new(request.size, panels);
        let existing = self
            .targets
            .iter()
            .position(|t| t.size == request.size && t.samples == samples);
        let resized = existing != Some(0);
        let changed = self.world.is_some_and(|world| world != request.world);

        if let Some(index) = existing {
            if index != 0 {
                self.targets.swap(0, index);
            }
        } else {
            // Free the least recently used attachments before allocating replacements.
            #[cfg(not(target_os = "android"))]
            self.targets.truncate(1);

            let target = self.resize(request.size, samples);
            self.targets.insert(0, target);

            #[cfg(target_os = "android")]
            self.targets.truncate(2);
        }

        if self.world != Some(request.world) {
            let mesh = if let Some(i) = self.meshes.iter().position(|(w, _)| *w == request.world) {
                self.meshes.remove(i).1
            } else {
                self.upload(PreparedMesh::new(request.world)?)
            };

            let seed = match request.world {
                World::Island { seed, .. } => seed,
                world => world.index() as u32,
            };
            self.brain = WorldBrain::step_deterministic(seed, request.time);
            self.meshes.insert(0, (request.world, mesh));
            self.meshes.truncate(3);
        }
        self.world = Some(request.world);

        let t = &mut self.targets[0];
        // A promoted target can still hold a snapshot from an earlier world switch.
        if changed || (!cfg!(target_os = "android") && resized) {
            t.snapshot = !resized && request.enter < 0.7;
        }

        let mesh = &self.meshes[0].1;
        let porch = mesh
            .porch
            .as_ref()
            .filter(|_| request.framing == Framing::Gathering);
        if let Some(porch) = porch {
            request.camera = porch.camera(request.camera.weights[2].clamp(0., 1.));
            request.enter = 1.;
            request.interaction.viewer_dir = request.camera.viewer_dir(1.);
        }
        let colony = mesh.island.as_ref().map(|island| &island.colony);
        let snow = colony.map_or(request.world == World::Frost, |a| a.bio == 1);
        self.brain.tick(
            request.time,
            request.interaction,
            request.night,
            colony,
            snow,
        );

        self.brain
            .swim(request.world, colony, &mesh.heights, request.night);

        let view = request.camera.viewer_dir(request.enter);
        let pose = Animals {
            quads: &mut self.joints,
            world: request.world,
            time: request.time,
            light: &mesh.light,
            brain: &mut self.brain,
        }
        .pose(view, colony);
        let mut projection = request.project(pose, &mesh.heights, mesh.island.as_ref(), porch);
        let [right, up] = [0, 1].map(|k| {
            let [x, y, z, _] = projection.params[k];
            [x, y, z]
        });
        projection.params[18..20].copy_from_slice(&mesh.cave_lights);
        projection.params[13][3] = self.brain.emit(&mut self.joints, right, up);
        ensure!(self.joints.len() <= MAX_BOX_FACES);

        if !t.snapshot {
            projection.composition[0] = 1.;
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let writes: [(&gpu::Buffer, &[u8]); 3] = [
            (&self.uniforms, bytemuck::cast_slice(&projection.params)),
            (
                &self.composition,
                bytemuck::cast_slice(&projection.composition),
            ),
            (&self.animals, bytemuck::cast_slice(&self.joints)),
        ];

        for (buffer, data) in writes {
            #[cfg(target_os = "android")]
            self.queue.write_buffer(buffer, 0, data);

            #[cfg(not(target_os = "android"))]
            if let Some(size) = gpu::BufferSize::new(data.len() as u64) {
                self.uploads
                    .write_buffer(&mut encoder, buffer, 0, size)
                    .copy_from_slice(data);
            }
        }

        // Readback waits for this submission, so the same chunk can serve the next frame.
        #[cfg(not(target_os = "android"))]
        self.uploads.finish_and_recall_on_submit(&encoder);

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
            let look = projection.params[2];
            let face_visible = |face: usize| -> bool {
                const EPS: f32 = 1e-4;
                match face {
                    0 => look[0] <= EPS,
                    1 => look[0] >= -EPS,
                    2 => look[1] <= EPS,
                    3 => look[1] >= -EPS,
                    _ => true,
                }
            };
            // Draw top faces first to maximize hardware Early-Z rejection on sides.
            debug_assert!(look[2] > 1e-4);
            let order = if look[0].abs() >= look[1].abs() {
                [5, 0, 1, 2, 3, 6]
            } else {
                [5, 2, 3, 0, 1, 6]
            };

            if !regions.hidden.is_empty() {
                pass.set_pipeline(&self.mask);
                for &[x, y, w, h] in &regions.hidden {
                    pass.set_scissor_rect(x, y, w, h);
                    pass.draw(0..4, 0..1);
                }
                pass.set_scissor_rect(0, 0, samples[0], samples[1]);
            }

            pass.set_pipeline(&self.terrain);
            pass.set_bind_group(0, &mesh.bindings, &[]);
            pass.set_vertex_buffer(0, mesh.quads.slice(..));
            for face in order {
                let range = &mesh.opaque_buckets[face];
                if !range.is_empty() && face_visible(face) {
                    pass.draw(0..4, range.clone());
                }
            }
            if !self.joints.is_empty() {
                pass.set_vertex_buffer(0, self.animals.slice(..));
                pass.draw(0..4, 0..self.joints.len() as u32);
            }
            if !mesh.foliage.is_empty() {
                pass.set_pipeline(&self.foliage);
                pass.set_vertex_buffer(0, mesh.quads.slice(..));
                pass.draw(0..4, mesh.foliage.clone());
            }
            pass.set_pipeline(&self.particles);
            let count = match request.world {
                World::Island { biome, .. } => {
                    [150, 228, 126, 179, 164, 142][usize::from(biome % 6)]
                }
                world => [105, 196, 77, 130, 122][world.index()],
            };
            pass.draw(0..4, 0..count);
        }
        {
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("Landscape composite"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &t.output_view,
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
            for &[x, y, w, h] in &regions.visible {
                pass.set_scissor_rect(x, y, w, h);
                pass.draw(0..3, 0..1);
            }
        }

        // Keep the original pitch, but transfer only the visible rectangles.
        for &[x, y, width, height] in &regions.visible {
            let mut source = t.output.as_image_copy();
            source.origin = gpu::Origin3d { x, y, z: 0 };
            encoder.copy_texture_to_buffer(
                source,
                gpu::TexelCopyBufferInfo {
                    buffer: &t.staging,
                    layout: gpu::TexelCopyBufferLayout {
                        offset: u64::from(y * t.row + x * 4),
                        bytes_per_row: Some(t.row),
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
        let submission = self.queue.submit([encoder.finish()]);
        let slice = t.staging.slice(..u64::from(t.row) * u64::from(size.height));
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
        for rect @ [x, y, w, h] in regions.visible {
            let stride = w as usize * 4;
            let start = (y * t.row + x * 4) as usize;
            let mut bytes = Vec::with_capacity(stride * h as usize);
            if stride == t.row as usize {
                bytes.extend_from_slice(&pixels[start..start + stride * h as usize]);
            } else {
                for row in pixels[start..].chunks(t.row as usize).take(h as usize) {
                    bytes.extend_from_slice(&row[..stride]);
                }
            }
            images.push((rect, bytes));
        }
        drop(pixels);
        t.staging.unmap();
        Ok(Output {
            images,
            hidden: regions.hidden,
            projection,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{motion::Slot, terrain::Shot};

    #[test]
    fn only_aligned_opaque_undersides_are_skipped() {
        let mut quad = [0.; 21];
        quad[3] = 4.25;
        quad[4] = 1.;
        quad[8] = 1.;
        assert_eq!(upload_bucket(&quad), None);

        quad[3] = 5.25;
        assert_eq!(upload_bucket(&quad), Some(5));
        quad[3] = 4.;
        quad[6] = 0.5;
        assert_eq!(upload_bucket(&quad), Some(6));
        quad[6] = 0.;
        quad[3] = 24. * 8. + 4.;
        assert_eq!(upload_bucket(&quad), Some(7));
    }

    #[test]
    fn prepared_mesh_keeps_baked_maps_and_packs_visible_faces_once() -> Result<()> {
        let world = World::Spruce;
        let mut original = Vec::new();
        GzDecoder::new(world.mesh()).read_to_end(&mut original)?;
        let mesh = PreparedMesh::new(world)?;
        let (heights, rest) = original.split_at(36 * 36);
        assert_eq!(&*mesh.heights, heights);
        assert_eq!(mesh.shadow, &rest[..288 * 288]);

        assert!(mesh.ranges[4].is_empty());
        let mut cursor = 0;
        for range in mesh.ranges {
            assert_eq!(range.start, cursor);
            assert!(range.end >= range.start);
            cursor = range.end;
        }

        assert!(cursor > 0);
        assert_eq!(mesh.ordered.len(), cursor as usize * STRIDE as usize);
        Ok(())
    }

    fn desktop_request() -> Request {
        Request {
            interaction: Default::default(),
            size: [1280, 1030],
            logical: [1280., 1030.],
            clip: [0., 0., 1., 1.],
            interactive: false,
            framing: Framing::Landscape,
            panels: [None; 2],
            world: World::Spruce,
            camera: Shot::Pond.camera(),
            time: 5.,
            night: 0.,
            enter: 1.,
            gain: 1.,
            offset: [0.; 2],
        }
    }

    #[cfg(not(target_os = "android"))]
    include!("../../../../test/ui/desktop/porch.rs");

    #[cfg(not(target_os = "android"))]
    #[test]
    #[ignore = "requires a desktop GPU"]
    fn desktop_targets_reuse_gesture_buffers_until_the_window_resizes() -> Result<()> {
        let mut renderer = Renderer::new_for_world(World::Spruce)?;
        let mut request = desktop_request();
        let viewport = [1280, 1030];
        let report = |renderer: &Renderer| {
            if let Some(stats) = renderer.device.generate_allocator_report() {
                eprintln!(
                    "viewport={:?} targets={} allocated={} reserved={}",
                    renderer.viewport,
                    renderer.targets.len(),
                    stats.total_allocated_bytes,
                    stats.total_reserved_bytes,
                );
            }
        };

        renderer.set_viewport(viewport);
        renderer.render(request)?;
        report(&renderer);

        {
            let full = renderer.targets[0].output.clone();
            // Simulate a world wipe interrupted by a gesture.
            renderer.targets[0].snapshot = true;

            let mut gesture = request;
            gesture.interactive = true;
            gesture.size = [576, 512];
            renderer.set_viewport(viewport);
            renderer.render(gesture)?;

            assert_eq!(renderer.targets.len(), 2);
            assert_eq!(renderer.targets[0].staging, renderer.targets[1].staging);
            report(&renderer);

            renderer.set_viewport(viewport);
            renderer.render(request)?;
            assert_eq!(renderer.targets[0].output, full);
            assert!(!renderer.targets[0].snapshot);

            request.size = [960, 740];
            renderer.render(request)?;
            assert_eq!(renderer.targets.len(), 2);
            assert_eq!(renderer.targets[1].output, full);
        }

        for size in [[1440, 900], [1920, 1080], [1280, 800]] {
            request.size = size;
            request.logical = size.map(|v| v as f32);
            renderer.set_viewport(size.map(|v| v as i32));
            assert!(renderer.targets.is_empty());

            renderer.render(request)?;
            assert_eq!(renderer.targets.len(), 1);
            report(&renderer);
        }

        Ok(())
    }

    #[test]
    #[ignore = "requires a desktop GPU"]
    fn panel_mask_matches_full_frame_in_every_visible_strip() -> Result<()> {
        let mut renderer = Renderer::new_for_world(World::Spruce)?;
        let mut request = desktop_request();
        let full = renderer.render(request)?;
        let (_, original) = &full.images[0];
        let panel = |x, width| {
            Some(Slot {
                x,
                y: 0.15,
                width,
                height: 0.79,
            })
        };

        for left in [None, panel(0.05, 0.37)] {
            request.panels = [left, panel(0.74, 0.21)];
            let frame = renderer.render(request)?;
            let mut bytes = 0;

            assert_eq!(frame.hidden.len(), 1 + usize::from(left.is_some()));
            for ([x, y, w, h], pixels) in frame.images {
                let stride = w as usize * 4;
                assert_eq!(pixels.len(), stride * h as usize);
                bytes += pixels.len();

                for (i, row) in pixels.chunks_exact(stride).enumerate() {
                    let offset = ((y as usize + i) * 1280 + x as usize) * 4;
                    assert!(
                        row == &original[offset..offset + stride],
                        "strip {x},{y}, row {i}"
                    );
                }
            }

            assert!(bytes < original.len());
        }
        Ok(())
    }
}
