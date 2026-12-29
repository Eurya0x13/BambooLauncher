use std::io::Read;

use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use wgpu as gpu;

use super::super::lighting::LightField;
use super::{DEPTH, FORMAT, Quad, World};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct GpuQuad {
    base: [f32; 4],
    u: [f32; 3],
    v: [f32; 3],
    paint: [f32; 3],
    sky: [u8; 4],
    sun: [u8; 4],
}

pub(super) const STRIDE: u64 = size_of::<GpuQuad>() as u64;

pub(super) fn pack_quad(q: &Quad) -> GpuQuad {
    let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
    GpuQuad {
        base: [q[0], q[1], q[2], q[3]],
        u: [q[4], q[5], q[6]],
        v: [q[7], q[8], q[9]],
        paint: [q[10], q[11], q[12]],
        sky: [byte(q[13]), byte(q[14]), byte(q[15]), byte(q[16])],
        sun: [byte(q[17]), byte(q[18]), byte(q[19]), byte(q[20])],
    }
}

pub(super) fn buffer(device: &gpu::Device, size: u64, usage: gpu::BufferUsages) -> gpu::Buffer {
    device.create_buffer(&gpu::BufferDescriptor {
        label: None,
        size,
        usage,
        mapped_at_creation: false,
    })
}

pub(super) fn scene_bind_layout(device: &gpu::Device) -> gpu::BindGroupLayout {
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

pub(super) fn pipeline(
    device: &gpu::Device,
    pipeline_layout: Option<&gpu::PipelineLayout>,
    shader: &gpu::ShaderModule,
    vertex: &str,
    fragment: &str,
    composite: bool,
    sample_count: u32,
) -> gpu::RenderPipeline {
    let particles = vertex == "particles";
    let attributes = gpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3,
        4 => Unorm8x4, 5 => Unorm8x4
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
            count: if composite { 1 } else { sample_count },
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

pub(super) fn group_with_layout(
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

pub(super) fn group(
    device: &gpu::Device,
    pipeline: &gpu::RenderPipeline,
    bindings: [gpu::BindingResource<'_>; 4],
) -> gpu::BindGroup {
    group_with_layout(device, &pipeline.get_bind_group_layout(0), bindings)
}

pub(super) struct PreparedMesh {
    pub(super) porch: Option<crate::terrain::lodge::Porch>,
    pub(super) light: Box<LightField>,
    pub(super) heights: Box<[u8]>,
    pub(super) shadow: Vec<u8>,
    pub(super) island: Option<crate::terrain::generator::Island>,
    pub(super) bounds: ([f32; 3], [f32; 3]),
    pub(super) ordered: Vec<u8>,
    pub(super) ranges: [std::ops::Range<u32>; 8],
}

pub(super) struct Mesh {
    pub(super) market: Option<gpu::Buffer>,
    pub(super) porch: Option<crate::terrain::lodge::Porch>,
    pub(super) light: Box<LightField>,
    pub(super) cave_lights: [[f32; 4]; 2],
    pub(super) island: Option<crate::terrain::generator::Island>,
    pub(super) heights: Box<[u8]>,
    pub(super) bounds: ([f32; 3], [f32; 3]),
    pub(super) quads: gpu::Buffer,
    /// Face codes index the ranges directly. -Z (4) stays empty, 6 is unculled.
    pub(super) opaque_buckets: [std::ops::Range<u32>; 7],
    pub(super) foliage: std::ops::Range<u32>,
    pub(super) bindings: gpu::BindGroup,
}

pub(super) struct ScenePipelines {
    pub(super) mask: gpu::RenderPipeline,
    pub(super) terrain: gpu::RenderPipeline,
    pub(super) foliage: gpu::RenderPipeline,
    pub(super) particles: gpu::RenderPipeline,
}

impl ScenePipelines {
    pub(super) fn new(
        device: &gpu::Device,
        shared: &gpu::PipelineLayout,
        shader: &gpu::ShaderModule,
        sample_count: u32,
    ) -> Self {
        Self {
            mask: pipeline(
                device,
                None,
                shader,
                "panel_mask",
                "panel_clear",
                false,
                sample_count,
            ),
            terrain: pipeline(
                device,
                Some(shared),
                shader,
                "terrain",
                "shade_opaque",
                false,
                sample_count,
            ),
            foliage: pipeline(
                device,
                Some(shared),
                shader,
                "terrain",
                "shade_foliage",
                false,
                sample_count,
            ),
            particles: pipeline(
                device,
                Some(shared),
                shader,
                "particles",
                "shade_particle",
                false,
                sample_count,
            ),
        }
    }
}

pub(super) fn upload_bucket(quad: &Quad) -> Option<usize> {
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
    pub(super) fn new(world: World) -> Result<Self> {
        let (island, porch, quads, shadow, heights, light) =
            if let World::Island { seed, biome } = world {
                let field = crate::terrain::generator::field(seed, biome);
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
                crate::terrain::dress::furnish(world, &light, &mut quads, None);
                let porch = Some(crate::terrain::lodge::presets::refit(
                    world, &mut quads, &light,
                ));
                crate::terrain::market::island::preset(world, &light, &mut quads);
                (None, porch, quads, shadow, heights, light)
            };

        ensure!(!quads.is_empty());
        let mut tags = Vec::with_capacity(quads.len());
        let mut counts = [0u32; 8];

        for quad in &quads {
            if let Some(bucket) = upload_bucket(quad) {
                tags.push(bucket as u8);
                counts[bucket] += 1;
            } else {
                tags.push(u8::MAX);
            }
        }

        let mut ranges: [std::ops::Range<u32>; 8] = std::array::from_fn(|_| 0..0);
        let mut offsets = [0usize; 8];
        let mut cursor = 0u32;
        for (i, count) in counts.into_iter().enumerate() {
            offsets[i] = cursor as usize * STRIDE as usize;
            ranges[i] = cursor..cursor + count;
            cursor += count;
        }

        let mut ordered = vec![0u8; cursor as usize * STRIDE as usize];
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for (quad, tag) in quads.iter().zip(tags) {
            if tag == u8::MAX {
                continue;
            }
            for k in 0..3 {
                let p0 = quad[k];
                let u = quad[4 + k];
                let v = quad[7 + k];
                let min_v = p0 + u.min(0.) + v.min(0.);
                let max_v = p0 + u.max(0.) + v.max(0.);
                lo[k] = lo[k].min(min_v);
                hi[k] = hi[k].max(max_v);
            }
            let packed = pack_quad(quad);
            let at = offsets[usize::from(tag)];
            ordered[at..at + STRIDE as usize].copy_from_slice(bytemuck::bytes_of(&packed));
            offsets[usize::from(tag)] = at + STRIDE as usize;
        }

        Ok(Self {
            porch,
            light: Box::new(light),
            heights,
            shadow,
            island,
            bounds: (lo, hi),
            ordered,
            ranges,
        })
    }
}
