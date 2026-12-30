//! A textured, perspective-correct ribbon for short, left-to-right text.
//! The scene receives a normal atlas sprite. Only the mesh changes during playback.
mod mesh;
use std::sync::Arc;

use bytemuck::Zeroable;
use gpui::{App, Bounds, Hsla, Pixels, RenderImage, ShapedLine, Window, px, size};
use gpui_renderer_wgpu::{self as renderer, ExternalImageBinding, ExternalTextureSlot, wgpu};
use wgpu::util::DeviceExt as _;

use super::{Effects, Key, gpu, rasterize, signature};
use mesh::{Ribbon, Vertex};

pub use mesh::duration;

#[derive(Default)]
pub struct PerspectiveText(Option<Surface>);

impl PerspectiveText {
    pub fn paint(
        &mut self,
        line: &ShapedLine,
        bounds: Bounds<Pixels>,
        time: f32,
        color: Hsla,
        window: &mut Window,
        cx: &App,
    ) -> Option<()> {
        let scale = window.scale_factor();
        let key = Key {
            device: gpu::device_id()?,
            scale,
            height: bounds.size.height,
            font_size: line.font_size,
            layout: signature(line),
            padding: (f32::from(bounds.size.height) * scale * 1.5).ceil() as u32,
        };
        if self.0.as_ref().is_none_or(|surface| surface.key != key) {
            self.0 = Some(Surface::new(line, key, cx.try_global::<Effects>()?)?);
        }
        let surface = self.0.as_mut()?;
        let tint = color.to_rgb();
        surface.draw(time, [tint.r, tint.g, tint.b, tint.a])?;
        let [w, h] = surface.mesh.extent.map(|n| px(n as f32 / scale));
        let dest = Bounds::centered_at(bounds.center(), size(w, h));
        window
            .paint_image(
                dest,
                dest,
                Default::default(),
                surface.image.clone(),
                0,
                false,
            )
            .ok()
    }
}

struct Surface {
    key: Key,
    mesh: Ribbon,
    vertices: Vec<Vertex>,
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    output: wgpu::TextureView,
    image: Arc<RenderImage>,
    _binding: ExternalImageBinding,
    last_frame: Option<(f32, [f32; 4])>,
}

impl Surface {
    fn new(line: &ShapedLine, key: Key, effects: &Effects) -> Option<Self> {
        let gpu = renderer::shared_gpu_device()?;
        if gpu.device_id != key.device || line.width <= px(0.) {
            return None;
        }
        let device = &gpu.device;
        let factor = key.scale;
        let width = f32::from(line.width) * factor;
        let height = f32::from(key.height) * factor;
        let mut edges = vec![0.];
        for glyph in line.runs.iter().flat_map(|run| run.glyphs.iter()) {
            let x = f32::from(glyph.position.x) * factor;
            if x > *edges.last()? && x < width {
                edges.push(x);
            }
        }
        let count = edges.len();
        edges.push(width);
        let extent = [width, height].map(|n| n.ceil() as u32 + key.padding * 2);
        let mask = rasterize(&*effects.fonts, line, &key, extent)?;
        let (filter, sharp, soft) = gpu::Filter::new(
            &mut effects.cache.borrow_mut(),
            extent,
            &mask,
            key.device,
            device.clone(),
            gpu.queue.clone(),
        )
        .ok()?;
        filter.update([1.; 4], 4. * factor)?;
        let mesh = Ribbon {
            extent,
            height,
            padding: key.padding as f32,
            edges,
        };
        let vertices = vec![Vertex::zeroed(); mesh::POINTS * count];
        let vertex = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Ribbon vertices"),
            size: size_of_val(vertices.as_slice()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Ribbon triangles"),
            contents: bytemuck::cast_slice(&mesh::indices(count)),
            usage: wgpu::BufferUsages::INDEX,
        });
        let pipeline = pipeline(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Ribbon masks"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&sharp),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&soft),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let [width, height] = extent;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Projected ribbon"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let output = texture.create_view(&Default::default());
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]));
        let slot = ExternalTextureSlot::register(key.device, output.clone());
        let binding = slot.bind(image.id, [0, 0, width, height]);
        Some(Self {
            key,
            mesh,
            vertices,
            vertex,
            index,
            pipeline,
            group,
            output,
            image,
            _binding: binding,
            last_frame: None,
        })
    }

    fn draw(&mut self, time: f32, tint: [f32; 4]) -> Option<()> {
        if self.last_frame == Some((time, tint)) {
            return Some(());
        }
        let gpu = renderer::shared_gpu_device()?;
        if gpu.device_id != self.key.device {
            return None;
        }
        self.mesh.write(time, tint, &mut self.vertices);
        gpu.queue
            .write_buffer(&self.vertex, 0, bytemuck::cast_slice(&self.vertices));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Project text"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.output,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_vertex_buffer(0, self.vertex.slice(..));
            pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(
                0..(mesh::INDICES * (self.mesh.edges.len() - 1)) as u32,
                0,
                0..1,
            );
        }
        gpu.queue.submit([encoder.finish()])?;
        self.last_frame = Some((time, tint));
        Some(())
    }
}

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    // Overlapping folds share one ink color. Retain the highest coverage
    // instead of letting a transparent triangle erase an earlier glyph.
    let coverage = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Max,
    };
    let shader = device.create_shader_module(wgpu::include_wgsl!("perspective/ribbon.wgsl"));
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("GPUI perspective mesh"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("project"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
            })],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("ink"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState { color: coverage, alpha: coverage }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}
