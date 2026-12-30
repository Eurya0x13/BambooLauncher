use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Context, Result};
use wgpu as gpu;

use super::super::{
    Projection, Request, World,
    regions::{Rect, Regions},
};
use super::{
    FORMAT, Renderer,
    pipeline::{PreparedMesh, buffer, group},
};

pub(crate) struct GpuSurface {
    texture: gpu::Texture,
    view: gpu::TextureView,
    pub slot: Arc<gpui_wgpu::ExternalTextureSlot>,
    size: [u32; 2],
    last_submission: std::sync::Mutex<Option<gpu::SubmissionIndex>>,
}

pub(super) struct ZeroCopyTarget {
    pub(super) surfaces: Vec<Arc<GpuSurface>>,
    pub(super) last_surface: Option<usize>,
    pub(super) previous: Option<Arc<GpuSurface>>,
}

pub(crate) struct GpuOutput {
    pub surface: Arc<GpuSurface>,
    pub rects: Vec<Rect>,
    pub hidden: Vec<Rect>,
    pub projection: Projection,
}

pub(super) struct SharedGpu {
    pub(super) device_id: u64,
    pub(super) errors: Option<Arc<gpui_wgpu::DeviceErrorState>>,
}

fn can_read_surface(renderer: Option<u64>, surface: u64, needs_recreate: bool) -> bool {
    !needs_recreate && renderer == Some(surface)
}

impl Renderer {
    pub(crate) fn new_for_world_shared(world: World) -> Result<Self> {
        let Some(shared) = gpui_wgpu::shared_gpu_device() else {
            return Self::new_for_world(world);
        };
        Self::new_with_shared_device(
            world,
            shared.device_id,
            shared.device,
            shared.queue,
            Some(shared.errors),
            &shared.adapter_info.name,
            shared.adapter_info.backend,
        )
    }

    pub(crate) fn new_with_shared_device(
        world: World,
        device_id: u64,
        device: Arc<gpu::Device>,
        queue: Arc<gpu::Queue>,
        errors: Option<Arc<gpui_wgpu::DeviceErrorState>>,
        adapter_name: &str,
        backend: gpu::Backend,
    ) -> Result<Self> {
        let shared = Some(SharedGpu { device_id, errors });
        if !std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
            let mut renderer = Self::from_device(
                device,
                queue,
                Arc::new(AtomicBool::new(false)),
                shared,
                adapter_name,
                backend,
            )?;
            let mesh = renderer.upload(PreparedMesh::new(world)?);
            renderer.meshes.push((world, mesh));
            return Ok(renderer);
        }

        std::thread::scope(|scope| {
            let Ok(job) = std::thread::Builder::new()
                .name("bamboo-mesh".into())
                .spawn_scoped(scope, move || PreparedMesh::new(world))
            else {
                let mut renderer = Self::from_device(
                    device,
                    queue,
                    Arc::new(AtomicBool::new(false)),
                    shared,
                    adapter_name,
                    backend,
                )?;
                let mesh = renderer.upload(PreparedMesh::new(world)?);
                renderer.meshes.push((world, mesh));
                return Ok(renderer);
            };

            let renderer = Self::from_device(
                device,
                queue,
                Arc::new(AtomicBool::new(false)),
                shared,
                adapter_name,
                backend,
            );
            let prepared = job
                .join()
                .map_err(|_| anyhow::anyhow!("Mesh worker panicked"))?;
            let mut renderer = renderer?;
            let mesh = renderer.upload(prepared?);
            renderer.meshes.push((world, mesh));
            Ok(renderer)
        })
    }

    pub(crate) fn is_zero_copy(&self) -> bool {
        self.shared.is_some()
    }

    pub(crate) fn needs_device_recreate(&self) -> bool {
        match &self.shared {
            Some(shared) => {
                shared
                    .errors
                    .as_ref()
                    .is_some_and(|errors| errors.device_lost())
                    || gpui_wgpu::active_device_id() != Some(shared.device_id)
            }
            None => gpui_wgpu::active_device_id().is_some(),
        }
    }

    pub(crate) fn render_gpu(&mut self, mut request: Request) -> Result<GpuOutput> {
        let device_id = self
            .shared
            .as_ref()
            .context("zero-copy render requires a shared GPUI device")?
            .device_id;
        let samples = request.samples();
        let regions = Regions::new(request.size, request.panels);
        let (changed, sample_count, projection) = self.prepare_frame(&mut request, samples)?;

        self.queue
            .write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&projection.params));
        self.queue.write_buffer(
            &self.composition,
            0,
            bytemuck::cast_slice(&projection.composition),
        );
        if !self.packed_joints.is_empty() {
            self.queue
                .write_buffer(&self.animals, 0, bytemuck::cast_slice(&self.packed_joints));
        }

        let (surface_index, surface) = {
            let t = &mut self.targets[0];
            let zc = t.zero_copy.as_mut().expect("zero-copy target");
            if changed
                && t.snapshot
                && let Some(prev) = zc.last_surface.and_then(|i| zc.surfaces.get(i).cloned())
            {
                t.blit = group(
                    &self.device,
                    &self.composite,
                    [
                        gpu::BindingResource::TextureView(&t.resolved),
                        gpu::BindingResource::TextureView(&prev.view),
                        gpu::BindingResource::Sampler(&self.bilinear),
                        self.composition.as_entire_binding(),
                    ],
                );
                zc.previous = Some(prev);
            }

            let free = zc
                .surfaces
                .iter()
                .position(|surface| Arc::strong_count(surface) == 1);
            if let Some(index) = free {
                let surface = Arc::clone(&zc.surfaces[index]);
                if let Some(sub) = surface
                    .last_submission
                    .lock()
                    .expect("submission lock")
                    .take()
                {
                    let _ = self.device.poll(gpu::PollType::Wait {
                        submission_index: Some(sub),
                        timeout: Some(Duration::from_secs(3)),
                    });
                }
                (index, surface)
            } else {
                use gpu::TextureUsages as U;
                let texture = self.device.create_texture(&gpu::TextureDescriptor {
                    label: Some("Landscape zero-copy"),
                    size: gpu::Extent3d {
                        width: request.size[0],
                        height: request.size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                let view = texture.create_view(&Default::default());
                let slot = gpui_wgpu::ExternalTextureSlot::register(device_id, view.clone());
                let surface = Arc::new(GpuSurface {
                    texture,
                    view,
                    slot,
                    size: request.size,
                    last_submission: std::sync::Mutex::new(None),
                });
                let index = zc.surfaces.len();
                zc.surfaces.push(Arc::clone(&surface));
                (index, surface)
            }
        };

        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode_passes(
            &mut encoder,
            &surface.view,
            &regions,
            &request,
            samples,
            sample_count,
            &projection,
            true,
        );
        let submission = self
            .queue
            .submit([encoder.finish()])
            .context("landscape zero-copy submission did not start")?;
        *surface.last_submission.lock().expect("submission lock") = Some(submission);

        if let Some(zc) = self.targets[0].zero_copy.as_mut() {
            zc.last_surface = Some(surface_index);
        }

        Ok(GpuOutput {
            surface,
            rects: regions.visible,
            hidden: regions.hidden,
            projection,
        })
    }

    pub(crate) fn snapshot_blur(
        &self,
        surface: &GpuSurface,
        target_w: u32,
        target_h: u32,
    ) -> Result<Option<Vec<u8>>> {
        // A queued render can replace the device while the UI is still displaying
        // the previous frame. Its Arc keeps the texture alive only on the old device.
        let device = self.shared.as_ref().map(|shared| shared.device_id);
        if !can_read_surface(
            device,
            surface.slot.device_id(),
            self.needs_device_recreate(),
        ) {
            return Ok(None);
        }

        let [width, height] = surface.size;
        let row = (width * 4).next_multiple_of(gpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(row) * u64::from(height);
        let staging = buffer(
            &self.device,
            bytes,
            gpu::BufferUsages::MAP_READ | gpu::BufferUsages::COPY_DST,
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            surface.texture.as_image_copy(),
            gpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: gpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            surface.texture.size(),
        );
        let submission = self
            .queue
            .submit([encoder.finish()])
            .context("landscape blur readback submission did not start")?;
        let slice = staging.slice(..bytes);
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
        let row_bytes = row as usize;
        let w = target_w.max(1);
        let h = target_h.max(1);
        // Convert straight RGBA texture into premultiplied BGRA for RenderImage blur.
        let thumb = image::RgbaImage::from_fn(w, h, |x, y| {
            let sx = (y * height / h) as usize * row_bytes + (x * width / w) as usize * 4;
            let a = u16::from(pixels[sx + 3]);
            let channel = |c| (u16::from(pixels[sx + c]) * a / 255) as u8;
            image::Rgba([channel(2), channel(1), channel(0), a as u8])
        });
        drop(pixels);
        staging.unmap();

        let mut soft = image::imageops::fast_blur(&thumb, 1.65);
        for p in soft.pixels_mut() {
            let a = u16::from(p[3]).max(1);
            for c in &mut p.0[..3] {
                *c = (u16::from(*c) * 255 / a).min(255) as u8;
            }
        }
        Ok(Some(soft.into_raw()))
    }
}

#[cfg(test)]
mod tests {
    use super::can_read_surface;

    #[test]
    fn blur_readback_requires_the_same_live_shared_device() {
        assert!(can_read_surface(Some(1), 1, false));
        // A new renderer has already replaced the owner of the queued texture.
        assert!(!can_read_surface(Some(2), 1, false));
        // The original renderer is still present, but GPUI reports it lost or replaced.
        assert!(!can_read_surface(Some(1), 1, true));
        // A private fallback device cannot read an earlier zero-copy frame.
        assert!(!can_read_surface(None, 1, false));
    }
}
