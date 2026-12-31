use super::*;
use crate::{motion::Slot, terrain::Shot};
use flate2::read::GzDecoder;
use std::io::Read;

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
include!("../../../../../test/ui/desktop/porch.rs");

#[cfg(not(target_os = "android"))]
#[test]
#[ignore = "requires a desktop GPU"]
fn market_background_has_no_holes_through_the_feathered_corners() -> Result<()> {
    // Match composite.wgsl at pixel centers, including the two overlapping
    // edge ramps in each corner. Only the final pass should lower opacity.
    let fade = |i: usize, len: usize, margin: f32| {
        let edge = i.min(len - i - 1) as f32 + 0.5;
        let t = (edge / (len as f32 * margin)).min(1.);
        t * t * (3. - 2. * t)
    };
    let mut renderer = Renderer::new_for_world(World::Spruce)?;
    let islands = (0..6).map(|biome| World::Island {
        seed: 600 + u32::from(biome),
        biome,
    });
    let mut failures = Vec::new();
    for world in World::ALL.into_iter().chain(islands) {
        for size in [[320, 448], [320, 258], [192, 416], [544, 240], [1063, 882]] {
            let frame = renderer.render(Request {
                size,
                logical: size.map(|v| v as f32),
                framing: Framing::Market(None),
                world,
                ..desktop_request()
            })?;
            let [w, h] = size.map(|v| v as usize);
            let mut holes = 0;
            let pixels = &frame.images[0].1;
            assert_eq!(pixels.len(), w * h * 4);
            for y in 0..h {
                let row = &pixels[y * w * 4..][..w * 4];
                let alpha = fade(y, h, 0.15) * 255.;
                for x in 0..w {
                    let expected = alpha * fade(x, w, 0.14);
                    let actual = f32::from(row[x * 4 + 3]);
                    holes += usize::from(actual + 1. < expected);
                }
            }
            if holes != 0 {
                failures.push((world, size, holes));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "transparent market pixels: {failures:?}"
    );
    Ok(())
}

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
        let full = renderer.targets[0]
            .readback
            .as_ref()
            .expect("readback target")
            .output
            .clone();
        // Simulate a world wipe interrupted by a gesture.
        renderer.targets[0].snapshot = true;

        let mut gesture = request;
        gesture.interactive = true;
        gesture.size = [576, 512];
        renderer.set_viewport(viewport);
        renderer.render(gesture)?;

        assert_eq!(renderer.targets.len(), 2);
        assert_eq!(
            renderer.targets[0].readback.as_ref().unwrap().staging,
            renderer.targets[1].readback.as_ref().unwrap().staging,
        );
        report(&renderer);

        renderer.set_viewport(viewport);
        renderer.render(request)?;
        assert_eq!(renderer.targets[0].readback.as_ref().unwrap().output, full,);
        assert!(!renderer.targets[0].snapshot);

        request.size = [960, 740];
        renderer.render(request)?;
        assert_eq!(renderer.targets.len(), 2);
        assert_eq!(renderer.targets[1].readback.as_ref().unwrap().output, full,);
    }

    request.world = World::Mesa;
    renderer.render(request)?;
    assert_eq!(renderer.meshes.len(), 2);
    renderer.trim();
    assert_eq!(renderer.meshes.len(), 1);
    assert_eq!(renderer.meshes[0].0, request.world);
    assert!(renderer.targets.is_empty());
    assert!(renderer.scratch.is_none());
    renderer.render(request)?;
    assert_eq!(renderer.targets.len(), 1);
    assert!(renderer.scratch.is_some());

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

#[test]
#[ignore = "requires a desktop GPU"]
fn panel_mask_matches_full_frame_under_ssaa() -> Result<()> {
    let mut renderer = Renderer::new_for_world(World::Island {
        seed: 12345,
        biome: 0,
    })?;
    for (size, logical, shot) in [
        ([707, 443], [707.2, 442.8], Shot::Panorama), // 2x SSAA (bilinear)
        ([640, 420], [640.0, 420.0], Shot::Fox),      // ~1.35x SSAA (4-tap tent)
    ] {
        let mut request = Request {
            size,
            logical,
            camera: shot.camera(),
            world: World::Island {
                seed: 12345,
                biome: 0,
            },
            ..desktop_request()
        };
        assert_ne!(request.samples(), request.size);
        let full = renderer.render(request)?;
        let (_, original) = &full.images[0];

        request.panels = [
            Some(Slot {
                x: 0.05,
                y: 0.14,
                width: 0.32,
                height: 0.76,
            }),
            Some(Slot {
                x: 0.65,
                y: 0.14,
                width: 0.28,
                height: 0.76,
            }),
        ];
        let frame = renderer.render(request)?;
        let mut bytes = 0;

        assert_eq!(frame.hidden.len(), 2);
        for ([x, y, w, h], pixels) in frame.images {
            let stride = w as usize * 4;
            assert_eq!(pixels.len(), stride * h as usize);
            bytes += pixels.len();
            for (i, row) in pixels.chunks_exact(stride).enumerate() {
                let offset = ((y as usize + i) * size[0] as usize + x as usize) * 4;
                assert!(
                    row == &original[offset..offset + stride],
                    "SSAA {size:?} strip {x},{y}, row {i}"
                );
            }
        }
        assert!(bytes < original.len());
    }
    Ok(())
}

#[test]
#[ignore = "requires a desktop GPU"]
fn static_margins_match_full_frame_byte_for_byte() -> Result<()> {
    let mut renderer = Renderer::new_for_world(World::Island {
        seed: 12345,
        biome: 0,
    })?;
    for (world, size, logical) in [
        (
            World::Island {
                seed: 12345,
                biome: 0,
            },
            [707, 443],
            [707.2, 442.8],
        ),
        (World::Spruce, [1440, 900], [1440., 900.]),
        (
            World::Island {
                seed: 12345,
                biome: 0,
            },
            [1920, 1080],
            [1920., 1080.],
        ),
    ] {
        let mut request = Request {
            size,
            logical,
            camera: Shot::Panorama.camera(),
            world,
            ..desktop_request()
        };
        let full = renderer.render(request)?;
        let [left, right] = full.projection.static_margins;
        assert!(
            left > 0. && right > 0.,
            "expected static margins for {world:?} {size:?}, got {left}/{right}"
        );
        let (_, original) = &full.images[0];

        // Advance time and sway yaw within panorama bounds: margins must stay identical.
        request.time += 1.7;
        request.camera.yaw += 0.026;
        let full_later = renderer.render(request)?;
        let (_, later) = &full_later.images[0];

        request.panels = [
            Some(Slot {
                x: 0.,
                y: 0.,
                width: left,
                height: 1.,
            }),
            Some(Slot {
                x: 1. - right,
                y: 0.,
                width: right,
                height: 1.,
            }),
        ];
        let partial = renderer.render(request)?;
        assert_eq!(partial.hidden.len(), 2);
        assert_eq!(partial.images.len(), 1);

        // Hidden margins from frame 0 must match frame 1 byte-for-byte.
        for [x, y, w, h] in partial.hidden {
            let stride = w as usize * 4;
            for row in 0..h as usize {
                let off = ((y as usize + row) * size[0] as usize + x as usize) * 4;
                assert!(
                    original[off..off + stride] == later[off..off + stride],
                    "static margin drift for {world:?} {size:?} at {x},{y} row {row}"
                );
            }
        }
        // Live center strip must match frame 1 byte-for-byte.
        let ([x, y, w, _], ref pixels) = partial.images[0];
        let stride = w as usize * 4;
        for (row, slice) in pixels.chunks_exact(stride).enumerate() {
            let off = ((y as usize + row) * size[0] as usize + x as usize) * 4;
            assert!(
                slice == &later[off..off + stride],
                "live center strip mismatch for {world:?} {size:?} at row {row}"
            );
        }
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
#[test]
#[ignore = "requires a desktop GPU"]
fn zero_copy_external_texture_matches_readback_through_gpui_renderer() -> Result<()> {
    use gpui_kit::{
        AtlasKey, Bounds, ContentMask, Corners, DevicePixels, ImageId, PlatformAtlas as _, Point,
        PolychromeSprite, RenderImageParams, ScaledPixels, Scene, Size,
    };
    use gpui_wgpu::WgpuHeadlessRenderer;
    use std::borrow::Cow;

    let mut gpui_renderer = WgpuHeadlessRenderer::new()?;
    let atlas = gpui_renderer.wgpu_atlas();
    let world = World::Island {
        seed: 12345,
        biome: 0,
    };
    let mut zero_copy = Renderer::new_with_shared_device(
        world,
        gpui_renderer.device_id(),
        Arc::clone(gpui_renderer.device()),
        Arc::clone(gpui_renderer.queue()),
        None,
        "headless",
        gpu::Backend::Vulkan,
    )?;
    let mut cpu_ref = Renderer::new_for_world(world)?;

    for (size, logical, panels) in [
        ([707, 443], [707.2, 442.8], [None; 2]),
        (
            [707, 443],
            [707.2, 442.8],
            [
                Some(Slot {
                    x: 0.,
                    y: 0.,
                    width: 0.12,
                    height: 1.,
                }),
                Some(Slot {
                    x: 0.88,
                    y: 0.,
                    width: 0.12,
                    height: 1.,
                }),
            ],
        ),
    ] {
        let request = Request {
            size,
            logical,
            panels,
            camera: Shot::Panorama.camera(),
            world,
            ..desktop_request()
        };
        let ref_out = cpu_ref.render(request)?;
        let gpu_out = zero_copy.render_gpu(request)?;
        assert_eq!(
            gpu_out.rects,
            ref_out.images.iter().map(|(r, _)| *r).collect::<Vec<_>>()
        );

        let [rect_x, rect_y, rect_w, rect_h] = gpu_out.rects[0];
        let image_id = ImageId(9_500_000 + usize::from(panels[0].is_some()));
        let _binding = gpu_out.surface.slot.bind(image_id, gpu_out.rects[0]);

        // The external binding must remain usable after the worker drops its pool.
        zero_copy.trim();
        let mut build_called = false;
        let tile = atlas
            .get_or_insert_with(
                AtlasKey::Image(RenderImageParams {
                    image_id,
                    frame_index: 0,
                }),
                &mut || {
                    build_called = true;
                    Ok(Some((Size::default(), Cow::Borrowed(&[]))))
                },
            )?
            .expect("external tile");
        assert!(!build_called, "zero-copy path must skip CPU atlas upload");

        let bounds = Bounds {
            origin: Point {
                x: ScaledPixels(0.),
                y: ScaledPixels(0.),
            },
            size: Size {
                width: ScaledPixels(rect_w as f32),
                height: ScaledPixels(rect_h as f32),
            },
        };
        let mut scene = Scene::default();
        scene.insert_primitive(PolychromeSprite {
            order: 0,
            pad: 0,
            grayscale: false.into(),
            opacity: 1.0,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Corners::default(),
            tile,
        });
        scene.finish();

        let rendered = gpui_renderer.render_to_image(
            &scene,
            Size {
                width: DevicePixels(rect_w as i32),
                height: DevicePixels(rect_h as i32),
            },
        )?;
        let (_, ref bgra) = ref_out.images[0];
        let mut max_diff = 0u8;
        for y in 0..rect_h {
            for x in 0..rect_w {
                let got = rendered.get_pixel(x, y).0;
                let off = (y as usize * rect_w as usize + x as usize) * 4;
                let expected_rgba = [bgra[off + 2], bgra[off + 1], bgra[off], bgra[off + 3]];
                // Headless GPUI renders into an opaque black target (alpha = 255),
                // so straight-alpha sprites blend to rgb * a over black.
                let a = u16::from(expected_rgba[3]);
                for c in 0..3 {
                    let blended = ((u16::from(expected_rgba[c]) * a + 127) / 255) as u8;
                    max_diff = max_diff.max(got[c].abs_diff(blended));
                }
            }
        }
        assert!(
            max_diff <= 1,
            "zero-copy GPUI output drifted from readback (max_diff={max_diff}) \
             on rect {rect_x},{rect_y} {rect_w}x{rect_h}"
        );

        // Verify double-buffering recycles surface once Stage drops it.
        let second = zero_copy.render_gpu(request)?;
        assert!(
            !Arc::ptr_eq(&gpu_out.surface, &second.surface),
            "in-use surface must not be overwritten while held"
        );
        drop(_binding);
        drop(gpu_out);
        let third = zero_copy.render_gpu(request)?;
        assert!(
            !Arc::ptr_eq(&second.surface, &third.surface),
            "third frame should reuse the freed first surface"
        );
        assert_eq!(
            zero_copy.targets[0]
                .zero_copy
                .as_ref()
                .unwrap()
                .surfaces
                .len(),
            2,
            "steady-state zero-copy pool must stay at 2 surfaces"
        );
    }
    Ok(())
}
