use std::sync::Arc;

use gpui_renderer_wgpu::{self as renderer, ExternalImageBinding, ExternalTextureSlot, wgpu};

pub use renderer::active_device_id as device_id;

#[derive(Default)]
pub struct Cache(Option<(u64, wgpu::ComputePipeline)>);

impl Cache {
    fn pipeline(&mut self, device: &wgpu::Device, id: u64) -> wgpu::ComputePipeline {
        if let Some((owner, pipeline)) = &self.0
            && *owner == id
        {
            return pipeline.clone();
        }
        let shader = device.create_shader_module(wgpu::include_wgsl!("blur.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("GPUI Gaussian blur"),
            layout: None,
            module: &shader,
            entry_point: Some("blur"),
            compilation_options: Default::default(),
            cache: None,
        });
        self.0 = Some((id, pipeline.clone()));
        pipeline
    }
}

const MAX_RADIUS: usize = 128;

// Uniform layout matches Params in blur.wgsl. Use a packed vec4 array so the
// weight table has the same stride on every backend, including Android Vulkan.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Zeroable, bytemuck::Pod)]
struct Params {
    color: [f32; 4],
    axis: [i32; 2],
    radius: i32,
    reserved: i32,
    weights: [[f32; 4]; 33],
}

impl Params {
    fn new(sigma: f32, color: [f32; 4]) -> Self {
        let sigma = sigma.max(0.01);
        let radius = ((3. * sigma).ceil() as usize).min(MAX_RADIUS);
        let mut weights = [[0.; 4]; 33];
        let kernel = &mut weights.as_flattened_mut()[..=radius];
        for (i, w) in kernel.iter_mut().enumerate() {
            *w = (-0.5 * (i as f32 / sigma).powi(2)).exp();
        }
        let total = 1. + 2. * kernel[1..].iter().sum::<f32>();
        for w in kernel {
            *w /= total;
        }
        Self {
            color,
            axis: [1, 0],
            radius: radius as i32,
            reserved: 0,
            weights,
        }
    }
}

struct Pass {
    group: wgpu::BindGroup,
    params: wgpu::Buffer,
}

pub struct Blur {
    _binding: ExternalImageBinding,
    filter: Filter,
}

pub(super) struct Filter {
    pipeline: wgpu::ComputePipeline,
    passes: [Pass; 2],
    extent: [u32; 2],
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

impl Blur {
    pub fn new(
        cache: &mut Cache,
        id: gpui::ImageId,
        extent: [u32; 2],
        mask: Arc<[u8]>,
    ) -> Result<Self, ()> {
        let gpu = renderer::shared_gpu_device().ok_or(())?;
        Self::on_device(
            cache,
            id,
            extent,
            &mask,
            gpu.device_id,
            gpu.device,
            gpu.queue,
        )
    }

    fn on_device(
        cache: &mut Cache,
        id: gpui::ImageId,
        extent: [u32; 2],
        mask: &[u8],
        device_id: u64,
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
    ) -> Result<Self, ()> {
        let (filter, _, output) = Filter::new(cache, extent, mask, device_id, device, queue)?;
        let slot = ExternalTextureSlot::register(device_id, output);
        Ok(Self {
            _binding: slot.bind(id, [0, 0, extent[0], extent[1]]),
            filter,
        })
    }

    pub fn update(&self, color: [f32; 4], sigma: f32) -> Option<()> {
        self.filter.update(color, sigma)
    }
}

impl Filter {
    pub(super) fn new(
        cache: &mut Cache,
        extent: [u32; 2],
        mask: &[u8],
        device_id: u64,
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
    ) -> Result<(Self, wgpu::TextureView, wgpu::TextureView), ()> {
        let limits = device.limits();
        if limits.max_storage_textures_per_shader_stage == 0
            || limits.max_compute_invocations_per_workgroup < 64
            || extent.into_iter().max().unwrap_or(0) > limits.max_texture_dimension_2d
        {
            return Err(());
        }
        let pipeline = cache.pipeline(&device, device_id);
        let [width, height] = extent;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let input = texture(
            "Title mask",
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureUsages::COPY_DST,
        );
        queue.write_texture(
            input.as_image_copy(),
            mask,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: None,
            },
            size,
        );
        let input = input.create_view(&Default::default());
        let target = |name| {
            texture(
                name,
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::STORAGE_BINDING,
            )
            .create_view(&Default::default())
        };
        let middle = target("Horizontal blur");
        let output = target("Title image");
        let pass = |src, dst| {
            let params = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Gaussian kernel"),
                size: size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Title blur"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(dst),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: params.as_entire_binding(),
                    },
                ],
            });
            Pass { group, params }
        };
        let passes = [pass(&input, &middle), pass(&middle, &output)];
        Ok((
            Self {
                pipeline,
                passes,
                extent,
                device,
                queue,
            },
            input,
            output,
        ))
    }

    pub fn update(&self, color: [f32; 4], sigma: f32) -> Option<()> {
        let mut params = Params::new(sigma, color);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let [w, h] = self.extent;
        for pass in &self.passes {
            self.queue
                .write_buffer(&pass.params, 0, bytemuck::bytes_of(&params));
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(&self.pipeline);
            compute.set_bind_group(0, &pass.group, &[]);
            compute.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            params.axis = [0, 1];
        }
        // Submission and GPUI's later sprite pass share the same queue.
        self.queue.submit([encoder.finish()]).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_is_preserved_at_every_scale() {
        for sigma in [0., 0.4, 1., 3.5, 7., 21., 42.] {
            let params = Params::new(sigma, [1.; 4]);
            let weights = params.weights.as_flattened();
            let sum = weights[0] + 2. * weights[1..].iter().sum::<f32>();
            assert!((sum - 1.).abs() < 0.00001);
            assert!(weights.windows(2).all(|pair| pair[0] >= pair[1]));
            assert!(params.radius as usize <= MAX_RADIUS);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a native wgpu adapter"]
fn gaussian_reaches_gpui_and_updates_the_same_tile() {
    use gpui::{
        AtlasKey, Bounds, ContentMask, DevicePixels, PlatformAtlas, PolychromeSprite,
        RenderImageParams, ScaledPixels, Scene, point, size,
    };

    let mut renderer = renderer::WgpuHeadlessRenderer::new().unwrap();
    let id = gpui::ImageId(9_100_001);
    let mut mask = [0; 33 * 33];
    for y in 12..=20 {
        mask[y * 33 + 12..=y * 33 + 20].fill(255);
    }
    let layer = Blur::on_device(
        &mut Cache::default(),
        id,
        [33, 33],
        &mask,
        renderer.device_id(),
        renderer.device().clone(),
        renderer.queue().clone(),
    )
    .unwrap();
    let tile = renderer
        .wgpu_atlas()
        .get_or_insert_with(
            AtlasKey::Image(RenderImageParams {
                image_id: id,
                frame_index: 0,
            }),
            &mut || panic!("external image tried to upload CPU pixels"),
        )
        .unwrap()
        .unwrap();
    let bounds = Bounds::new(
        point(ScaledPixels(0.), ScaledPixels(0.)),
        size(ScaledPixels(33.), ScaledPixels(33.)),
    );
    let mut scene = Scene::default();
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        pad: 0,
        grayscale: false.into(),
        opacity: 1.,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Default::default(),
        tile,
    });
    scene.finish();
    let dim = size(DevicePixels(33), DevicePixels(33));
    layer.update([1., 0., 0., 1.], 2.).unwrap();
    let blurred = renderer.render_to_image(&scene, dim).unwrap();
    let red = |x, y| blurred.get_pixel(x, y).0[0];
    assert!(red(16, 16) > 210 && red(16, 16) < 255);
    assert!(red(20, 16) > red(21, 16) && red(21, 16) > red(23, 16));
    assert!(red(23, 16) > red(26, 16) && red(27, 16) == 0);
    assert!(red(21, 16).abs_diff(red(16, 21)) <= 2);
    assert_eq!(red(21, 16), red(11, 16));
    layer.update([0., 1., 0., 1.], 0.).unwrap();
    let sharp = renderer.render_to_image(&scene, dim).unwrap();
    assert_eq!(sharp.get_pixel(16, 16).0, [0, 255, 0, 255]);
    assert_eq!(sharp.get_pixel(21, 16).0, [0, 0, 0, 255]);
}
