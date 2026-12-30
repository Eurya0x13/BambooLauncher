use super::*;
use image::Rgba;

fn pose(yaw: f32) -> Pose {
    Pose {
        yaw,
        pitch: 0.,
        ..Pose::default()
    }
}

#[test]
fn front_back_and_hat_use_their_own_texels() {
    let mut atlas = RgbaImage::new(64, 64);
    for y in 8..16 {
        for x in 8..16 {
            atlas.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            atlas.put_pixel(x + 16, y, Rgba([0, 0, 255, 255]));
            atlas.put_pixel(x + 32, y, Rgba([0, 255, 0, 128]));
        }
    }

    let front = render(&atlas, Model::Classic, None, pose(0.));
    let back = render(&atlas, Model::Classic, None, pose(PI));
    let [b, g, r, a] = front.get_pixel(192, 78).0;

    assert!(g > 100 && r > 100 && b == 0 && a == 255);
    let [b, g, r, a] = back.get_pixel(192, 78).0;
    assert!(b > 220 && g == 0 && r == 0 && a == 255);
}

#[test]
fn isolated_top_texels_connect_to_head_without_filling_transparent_neighbors() {
    let mut atlas = RgbaImage::new(64, 64);
    atlas.put_pixel(44, 1, Rgba([255, 0, 0, 255]));

    for pitch in [0., -0.08, -0.25] {
        let frame = render(&atlas, Model::Slim, None, Pose { pitch, ..pose(0.) });
        let first = (0..100).find(|&y| frame[(196, y)][3] >= 128).unwrap();
        assert!(frame[(196, first)][2] > 0);
        assert_eq!(frame[(183, first)][3], 0);
        assert!((first..100).all(|y| frame[(196, y)][3] >= 128));
    }
}

#[test]
fn supersampling_resolves_actual_coverage_and_preserves_texels() {
    let mut canvas = Canvas::<12>::new(0., V(0., 0., 0.));
    let atlas = RgbaImage::from_pixel(1, 1, Rgba([240, 30, 60, 255]));
    let draw = |c: &mut Canvas<12>| {
        c.face::<false>(
            &atlas,
            [V(2.25, 2., 0.), V(8.5, 2., 0.), V(2.25, 10., 0.)],
            [0, 0, 1, 1],
            false,
            false,
            false,
            0.,
        )
    };

    draw(&mut canvas);
    let solid = canvas.pixels[(5, 5)];
    canvas.find_edges();
    assert!(!canvas.edges.is_empty());
    draw(&mut canvas);
    canvas.resolve_edges();
    assert_eq!(canvas.pixels[(5, 5)], solid);
    assert_eq!(canvas.pixels[(1, 5)][3], 0);
    assert_eq!(canvas.pixels[(2, 5)][3], 191);
    assert_eq!(canvas.pixels[(8, 5)][3], 128);
    assert_eq!(&canvas.pixels[(8, 5)].0[..3], &solid.0[..3]);
}

#[test]
fn legacy_arms_are_mirrored() {
    let mut atlas = RgbaImage::new(64, 32);
    for y in 20..32 {
        for x in 44..48 {
            atlas.put_pixel(x, y, Rgba([50 * (x - 43) as u8, 0, 0, 255]));
        }
    }

    let front = render(&atlas, Model::Classic, None, pose(0.));
    assert_ne!(front.get_pixel(120, 165), front.get_pixel(145, 165));

    for x in 120..146 {
        assert_eq!(front.get_pixel(x, 165), front.get_pixel(383 - x, 165));
    }
}

#[test]
fn spin_returns_to_rest_and_fits_the_preview() {
    assert_eq!(Flourish::spin(0., 1.), Flourish::default());
    assert_eq!(Flourish::spin(1., 1.), Flourish::default());
    assert!(Flourish::spin(0.45, 1.).lift > 1.9);
    let atlas = super::super::Skin::builtin(Model::Classic)
        .unwrap()
        .rgba()
        .unwrap();
    let cape = RgbaImage::from_pixel(64, 32, Rgba([0, 128, 64, 255]));

    for i in 0..=24 {
        let t = i as f32 / 24.;
        for pitch in [-0.85, -0.3, 0., 0.3, 0.85] {
            let frame = render_at::<96>(
                &atlas,
                Model::Classic,
                Some(&cape),
                Pose {
                    yaw: 2. * PI * t * t * (3. - 2. * t),
                    pitch,
                    turn: (PI * t).sin().powi(2),
                    flourish: Flourish::spin(t, 1.),
                    ..Pose::default()
                },
            );
            assert!(
                frame
                    .enumerate_pixels()
                    .all(|(x, y, c)| c[3] == 0 || (x > 0 && x < 95 && y > 0 && y < 95)),
                "clipping at {t} {pitch}"
            );
        }
    }
}

#[test]
fn blinking_is_limited_to_uncovered_eyes() {
    for model in [Model::Slim, Model::Classic] {
        let mut atlas = super::super::Skin::builtin(model).unwrap().rgba().unwrap();
        assert!(has_eyes(&atlas));
        let draw = |yaw, blink| {
            render(
                &atlas,
                model,
                None,
                Pose {
                    yaw,
                    blink,
                    ..Pose::default()
                },
            )
        };
        assert_ne!(draw(0., 0.), draw(0., 1.));
        assert_eq!(draw(PI, 0.), draw(PI, 1.));
        atlas.put_pixel(42, 12, Rgba([0, 0, 0, 255]));
        assert!(!has_eyes(&atlas));
    }

    assert!(!has_eyes(&RgbaImage::new(64, 32)));
}

#[test]
fn shaded_eyes_blink_below_bangs_but_not_through_accessories() {
    let mut atlas = RgbaImage::new(64, 64);
    for (outer, inner) in [(9, 10), (14, 13)] {
        atlas.put_pixel(outer + 32, 12, Rgba([20, 20, 20, 255]));
        atlas.put_pixel(outer, 13, Rgba([92, 84, 90, 255]));
        atlas.put_pixel(inner, 13, Rgba([35, 33, 31, 255]));
        atlas.put_pixel(outer, 14, Rgba([220, 213, 212, 255]));
        atlas.put_pixel(inner, 14, Rgba([110, 102, 104, 255]));
        atlas.put_pixel(outer, 15, Rgba([233, 201, 188, 255]));
        atlas.put_pixel(inner, 15, Rgba([245, 221, 209, 255]));
    }

    assert_eq!(eye_rows(&atlas), Some((13, 14)));
    let draw = |blink| {
        render(
            &atlas,
            Model::Slim,
            None,
            Pose {
                blink,
                ..Pose::default()
            },
        )
    };
    assert_ne!(draw(0.), draw(1.));

    atlas.put_pixel(42, 13, Rgba([0, 0, 0, 255]));
    assert!(!has_eyes(&atlas));
    atlas.put_pixel(42, 13, Rgba([0; 4]));
    atlas.put_pixel(13, 14, Rgba([255; 4]));
    assert!(!has_eyes(&atlas));
}

#[test]
fn both_models_fit_the_default_view() {
    let (yaw, pitch) = super::super::player::DEFAULT_VIEW;
    for model in [Model::Slim, Model::Classic] {
        let atlas = super::super::Skin::builtin(model).unwrap().rgba().unwrap();
        let frame = render(
            &atlas,
            model,
            None,
            Pose {
                yaw,
                pitch,
                ..Pose::default()
            },
        );
        assert!(frame.pixels().filter(|p| p[3] != 0).count() > 12000);
        assert!(
            frame
                .enumerate_pixels()
                .all(|(x, y, p)| p[3] == 0 || (x > 0 && y > 0 && x < 383 && y < 383))
        );
        assert!(frame != render(&atlas, model, None, pose(PI)));
    }
}

#[test]
fn cape_displays_outward_face_behind_torso() {
    let atlas = RgbaImage::new(64, 64);
    let mut cape = RgbaImage::new(64, 32);

    for y in 1..17 {
        for x in 1..11 {
            cape.put_pixel(x, y, Rgba([255, 0, 0, 255]));
        }
    }

    let draw = |angle| render(&atlas, Model::Classic, Some(&cape), pose(angle));
    assert_eq!(draw(0.).get_pixel(192, 192)[2], 0);
    let rear = draw(PI);
    assert!(rear.get_pixel(192, 192)[2] > 200);
}
