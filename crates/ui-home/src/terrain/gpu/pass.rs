use std::sync::atomic::Ordering;

use anyhow::{Result, ensure};
use wgpu::{self as gpu, util::DeviceExt as _};

use super::super::{
    Framing, Projection, Request, World,
    animals::{Animals, WorldBrain},
    regions::Regions,
};
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
use super::zero_copy::ZeroCopyTarget;
use super::{
    DEPTH, FORMAT, MAX_BOX_FACES, Renderer, SAMPLES,
    pipeline::{PreparedMesh, STRIDE, buffer, group, pack_quad},
};

pub(super) struct ReadbackTarget {
    pub(super) row: u32,
    pub(super) output: gpu::Texture,
    pub(super) output_view: gpu::TextureView,
    pub(super) previous: Option<gpu::Texture>,
    pub(super) staging: gpu::Buffer,
}

pub(super) struct Targets {
    pub(super) snapshot: bool,
    pub(super) size: [u32; 2],
    pub(super) samples: [u32; 2],
    pub(super) resolved: gpu::TextureView,
    pub(super) blit: gpu::BindGroup,
    pub(super) readback: Option<ReadbackTarget>,
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    pub(super) zero_copy: Option<ZeroCopyTarget>,
}

impl Renderer {
    fn ensure_scratch(&mut self, samples: [u32; 2], sample_count: u32) {
        if self
            .scratch
            .as_ref()
            .is_some_and(|(s, c, _, _)| *s == samples && *c == sample_count)
        {
            return;
        }

        // Release previous transient attachments before allocating replacements.
        self.scratch = None;
        let source = gpu::Extent3d {
            width: samples[0],
            height: samples[1],
            depth_or_array_layers: 1,
        };
        let transient =
            gpu::TextureUsages::RENDER_ATTACHMENT | gpu::TextureUsages::TRANSIENT_ATTACHMENT;
        let make = |format| {
            self.device
                .create_texture(&gpu::TextureDescriptor {
                    label: None,
                    size: source,
                    mip_level_count: 1,
                    sample_count,
                    dimension: gpu::TextureDimension::D2,
                    format,
                    usage: transient,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let color = (sample_count > 1).then(|| make(FORMAT));
        self.scratch = Some((samples, sample_count, color, make(DEPTH)));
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
                texture_binding_view_dimension: None,
            })
        };
        let view = |texture: gpu::Texture| texture.create_view(&Default::default());
        let resolved = view(make(
            source,
            FORMAT,
            1,
            U::RENDER_ATTACHMENT | U::TEXTURE_BINDING,
        ));
        let blit = group(
            device,
            &self.composite,
            [
                gpu::BindingResource::TextureView(&resolved),
                gpu::BindingResource::TextureView(&self.placeholder),
                gpu::BindingResource::Sampler(&self.bilinear),
                self.composition.as_entire_binding(),
            ],
        );

        #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
        if self.shared.is_some() {
            return Targets {
                snapshot: false,
                size: [width, height],
                samples,
                resolved,
                blit,
                readback: None,
                zero_copy: Some(ZeroCopyTarget {
                    surfaces: Vec::with_capacity(3),
                    last_surface: None,
                    previous: None,
                }),
            };
        }

        let output = make(size, FORMAT, 1, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let output_view = output.create_view(&Default::default());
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
            && let Some(other) = self.targets.first_mut().and_then(|t| t.readback.as_mut())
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
            resolved,
            blit,
            readback: Some(ReadbackTarget {
                row,
                output,
                output_view,
                previous: None,
                staging,
            }),
            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            zero_copy: None,
        }
    }

    pub(super) fn prepare_frame(
        &mut self,
        request: &mut Request,
        samples: [u32; 2],
    ) -> Result<(bool, u32, Projection)> {
        ensure!(!self.failed.load(Ordering::Relaxed), "Scene device lost");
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

        // True supersampling (>= 2x pixels) and low-res interactive gestures
        // render directly at 1x into `resolved`, skipping 4x MSAA clear/resolve.
        let supersampled = u64::from(samples[0]) * u64::from(samples[1])
            >= u64::from(request.size[0]) * u64::from(request.size[1]) * 2;
        let sample_count = if request.interactive || supersampled {
            1
        } else {
            SAMPLES
        };
        self.ensure_scratch(samples, sample_count);

        let t = &mut self.targets[0];
        // A promoted target can still hold a snapshot from an earlier world switch.
        if changed || (!cfg!(target_os = "android") && resized) {
            t.snapshot = !resized && request.enter < 0.7;
        }
        if t.snapshot && request.enter >= 0.7 {
            t.snapshot = false;
        }

        let mut cleared_previous = false;
        if !t.snapshot {
            if let Some(rb) = &mut t.readback
                && rb.previous.take().is_some()
            {
                cleared_previous = true;
            }
            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            if let Some(zc) = &mut t.zero_copy
                && zc.previous.take().is_some()
            {
                cleared_previous = true;
            }
        }
        if cleared_previous {
            t.blit = group(
                &self.device,
                &self.composite,
                [
                    gpu::BindingResource::TextureView(&t.resolved),
                    gpu::BindingResource::TextureView(&self.placeholder),
                    gpu::BindingResource::Sampler(&self.bilinear),
                    self.composition.as_entire_binding(),
                ],
            );
        }

        if let Framing::Market(pet) = request.framing {
            let mesh = &mut self.meshes[0].1;
            mesh.market.get_or_insert_with(|| {
                let faces = super::super::market::terrace(request.world);
                let packed: Vec<_> = faces.iter().map(pack_quad).collect();
                self.device
                    .create_buffer_init(&gpu::util::BufferInitDescriptor {
                        label: Some("Market terrace"),
                        contents: bytemuck::cast_slice(&packed),
                        usage: gpu::BufferUsages::VERTEX,
                    })
            });
            let projection = super::super::market::projection(request, mesh.island.as_ref());
            let axes = [0, 1, 2].map(|k| {
                let [x, y, z, _] = projection.params[k];
                [x, y, z]
            });
            let resident = mesh.island.as_ref().map(|island| island.colony.species);
            super::super::animals::draw_keeper(
                &mut self.joints,
                request.world,
                resident,
                axes,
                request.night,
                pet,
            );
            ensure!(self.joints.len() <= MAX_BOX_FACES);
            self.packed_joints.clear();
            self.packed_joints.extend(self.joints.iter().map(pack_quad));
            return Ok((changed, sample_count, projection));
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
        let mut projection = request.project_with_bounds(
            pose,
            &mesh.heights,
            mesh.island.as_ref(),
            porch,
            Some(mesh.bounds),
        );
        let [right, up] = [0, 1].map(|k| {
            let [x, y, z, _] = projection.params[k];
            [x, y, z]
        });
        projection.params[18..20].copy_from_slice(&mesh.cave_lights);
        projection.params[13][3] = self.brain.emit(&mut self.joints, right, up);
        ensure!(self.joints.len() <= MAX_BOX_FACES);
        self.packed_joints.clear();
        self.packed_joints.extend(self.joints.iter().map(pack_quad));

        if !self.targets[0].snapshot {
            projection.composition[0] = 1.;
        }
        Ok((changed, sample_count, projection))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_passes(
        &self,
        encoder: &mut gpu::CommandEncoder,
        output_view: &gpu::TextureView,
        regions: &Regions,
        request: &Request,
        samples: [u32; 2],
        sample_count: u32,
        projection: &Projection,
        zero_copy: bool,
    ) {
        let (_, _, msaa_color, depth_view) = self.scratch.as_ref().expect("scratch attachments");
        let pipelines = if sample_count > 1 {
            &self.msaa4
        } else {
            &self.single
        };
        let t = &self.targets[0];
        let mesh = &self.meshes[0].1;

        {
            let (color_view, resolve_target, color_store) = match msaa_color {
                Some(msaa) => (msaa, Some(&t.resolved), gpu::StoreOp::Discard),
                None => (&t.resolved, None, gpu::StoreOp::Store),
            };
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("Landscape"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: gpu::Operations {
                        load: gpu::LoadOp::Clear(gpu::Color::TRANSPARENT),
                        store: color_store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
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
                let [out_w, out_h] = request.size;
                let [samp_w, samp_h] = samples;
                let pad = if samples != request.size {
                    2u32
                } else if zero_copy {
                    1u32
                } else {
                    0u32
                };
                pass.set_pipeline(&pipelines.mask);
                for &[x, y, w, h] in &regions.hidden {
                    let (mx, my, mw, mh) =
                        if pad == 0 {
                            (x, y, w, h)
                        } else {
                            let sx0 = ((f64::from(x) * f64::from(samp_w) / f64::from(out_w)).ceil()
                                as u32)
                                .saturating_add(pad);
                            let sy0 = ((f64::from(y) * f64::from(samp_h) / f64::from(out_h)).ceil()
                                as u32)
                                .saturating_add(pad);
                            let sx1 = ((f64::from(x + w) * f64::from(samp_w) / f64::from(out_w))
                                .floor() as u32)
                                .saturating_sub(pad);
                            let sy1 = ((f64::from(y + h) * f64::from(samp_h) / f64::from(out_h))
                                .floor() as u32)
                                .saturating_sub(pad);
                            if sx1 <= sx0 || sy1 <= sy0 {
                                continue;
                            }
                            (sx0, sy0, sx1 - sx0, sy1 - sy0)
                        };
                    pass.set_scissor_rect(mx, my, mw, mh);
                    pass.draw(0..4, 0..1);
                }
                pass.set_scissor_rect(0, 0, samples[0], samples[1]);
            }

            pass.set_pipeline(&pipelines.terrain);
            pass.set_bind_group(0, &mesh.bindings, &[]);
            // The market has its own continuous bank. Drawing the panorama too
            // can put a sheer rock face or a waterfall through the shop roof.
            let in_market = matches!(request.framing, Framing::Market(_));
            if in_market {
                let market = mesh.market.as_ref().expect("prepared market terrace");
                pass.set_vertex_buffer(0, market.slice(..));
                pass.draw(0..4, 0..(market.size() / STRIDE) as u32);
            } else {
                pass.set_vertex_buffer(0, mesh.quads.slice(..));
                for face in order {
                    let range = &mesh.opaque_buckets[face];
                    if !range.is_empty() && face_visible(face) {
                        pass.draw(0..4, range.clone());
                    }
                }
            }
            if !self.packed_joints.is_empty() {
                pass.set_vertex_buffer(0, self.animals.slice(..));
                pass.draw(0..4, 0..self.packed_joints.len() as u32);
            }
            if !in_market && !mesh.foliage.is_empty() {
                pass.set_pipeline(&pipelines.foliage);
                pass.set_vertex_buffer(0, mesh.quads.slice(..));
                pass.draw(0..4, mesh.foliage.clone());
            }
            pass.set_pipeline(&pipelines.particles);
            let count = match request.world {
                World::Island { biome, .. } => {
                    [148, 226, 124, 177, 162, 140][usize::from(biome % 6)]
                }
                world => [103, 194, 75, 128, 120][world.index()],
            };
            pass.draw(0..4, 0..count);
        }

        {
            let load = if regions.hidden.is_empty() {
                // SAFETY: fullscreen triangle writes every pixel in output without blending.
                unsafe { gpu::LoadOp::DontCare(gpu::LoadOpDontCare::enabled()) }
            } else {
                gpu::LoadOp::Clear(gpu::Color::TRANSPARENT)
            };
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("Landscape composite"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: output_view,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load,
                        store: gpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.composite);
            pass.set_bind_group(0, &t.blit, &[]);
            let [max_w, max_h] = request.size;
            for &[x, y, w, h] in &regions.visible {
                let (sx, sy, sw, sh) = if zero_copy && !regions.hidden.is_empty() {
                    // Pad scissor by 1px so fractional-DPR linear filtering never samples
                    // cleared transparent borders outside a sub-rect tile.
                    let x0 = x.saturating_sub(1);
                    let y0 = y.saturating_sub(1);
                    let x1 = (x + w + 1).min(max_w);
                    let y1 = (y + h + 1).min(max_h);
                    (x0, y0, x1 - x0, y1 - y0)
                } else {
                    (x, y, w, h)
                };
                pass.set_scissor_rect(sx, sy, sw, sh);
                pass.draw(0..3, 0..1);
            }
        }
    }
}
