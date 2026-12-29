use super::*;
use image::Rgba;

fn patch(atlas: &mut RgbaImage, rect: [u32; 4], rgba: [u8; 4]) {
    let [x, y, w, h] = rect;
    for row in y..y + h {
        for col in x..x + w {
            atlas[(col, row)] = Rgba(rgba);
        }
    }
}

#[test]
fn hat_uses_straight_color_on_transparent_and_opaque_backgrounds() {
    let mut atlas = RgbaImage::new(64, 64);
    for alpha in [255, 128, 64] {
        patch(&mut atlas, [40, 8, 8, 8], [200, 0, 0, alpha]);
        let frame = render(&atlas, Model::Classic, None, Pose::default());
        let rim = frame[(151, 75)].0;
        let face = frame[(192, 75)].0;
        assert_eq!(rim, [0, 0, 204, alpha]);
        assert_eq!(face[3], 255);
        assert!(face[2].abs_diff((204 * alpha as u16 / 255) as u8) <= 1);
    }
}

#[test]
fn nearly_opaque_back_of_an_open_hat_remains_visible_from_inside() {
    let mut atlas = RgbaImage::new(64, 64);
    patch(&mut atlas, [56, 8, 8, 8], [200, 0, 0, 254]);
    let frame = render(&atlas, Model::Slim, None, Pose::default());
    assert_eq!(frame[(151, 75)][3], 254);
    assert_eq!(frame[(192, 75)][2], 0);
}

#[test]
fn transparent_layers_preserve_cape_coverage_and_color() {
    let base = RgbaImage::new(64, 64);
    let mut atlas = base.clone();
    let cape = RgbaImage::from_pixel(64, 32, Rgba([0, 200, 0, 255]));
    for rect in [
        [32, 0, 32, 16],
        [0, 32, 64, 16],
        [0, 48, 16, 16],
        [48, 48, 16, 16],
    ] {
        patch(&mut atlas, rect, [200, 0, 0, 128]);
    }

    for shape in [Model::Classic, Model::Slim] {
        let a = render(&base, shape, Some(&cape), Pose::default());
        let b = render(&atlas, shape, Some(&cape), Pose::default());
        for y in 1..383 {
            for x in 1..383 {
                // Ignore the antialiased silhouette, whose covered area may change.
                if [(x, y), (x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .into_iter()
                    .all(|p| a[p][3] == 255 && a[p][1] > 0)
                {
                    assert_eq!(b[(x, y)][3], 255);
                    assert!(b[(x, y)][1] > 0);
                }
            }
        }
    }
}

#[test]
fn lower_rows_on_the_sole_face_the_toes_at_every_resolution() {
    let mut atlas = RgbaImage::new(64, 64);
    patch(&mut atlas, [8, 16, 4, 2], [200, 0, 0, 255]);
    patch(&mut atlas, [8, 18, 4, 2], [0, 0, 200, 255]);
    let pose = || Pose {
        pitch: 0.75,
        ..Pose::default()
    };

    let mut brightness = None;
    for frame in [
        render(&atlas, Model::Classic, None, pose()),
        portrait_medium(&atlas, Model::Classic, None, pose()),
        portrait(&atlas, Model::Classic, None, pose()),
    ] {
        let scaled = |x: u32| x * frame.width() / 384;
        let toe = frame[(scaled(173), scaled(296))];
        let heel = frame[(scaled(173), scaled(309))];
        assert!(toe[0] > 0 && toe[2] == 0);
        assert!(heel[2] > 0 && heel[0] == 0);
        assert_eq!(toe[0], *brightness.get_or_insert(toe[0]));
    }
}

#[test]
fn discarded_legacy_hat_does_not_block_blinks() {
    let mut atlas = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 255]));
    patch(&mut atlas, [8, 8, 8, 8], [200, 30, 40, 255]);
    for x in [9, 14] {
        atlas[(x, 13)] = Rgba([255; 4]);
    }
    for x in [10, 13] {
        atlas[(x, 13)] = Rgba([4, 4, 4, 255]);
    }

    assert!(has_eyes(&atlas));
}

#[test]
fn sleeve_edges_reach_the_arm_in_profile_without_covering_clear_rows() {
    for (shape, width) in [(Model::Classic, 4), (Model::Slim, 3)] {
        let mut atlas = RgbaImage::new(64, 64);
        patch(&mut atlas, [44, 41, width, 4], [255, 0, 0, 255]);
        patch(&mut atlas, [52, 57, width, 4], [255, 0, 0, 255]);

        for side in [-1., 1.] {
            for delta in [-0.02, 0., 0.02] {
                let pose = Pose {
                    yaw: side * (PI / 2. + delta),
                    ..Pose::default()
                };
                let frame = portrait(&atlas, shape, None, pose);
                let red = |x: u32, y| frame[(if side > 0. { x } else { 767 - x }, y)][2];

                // At 19 pixels per texel, the arm ends at 422 and the sleeve at 426.75.
                // A slight rotation shifts both by up to three pixels.
                let start = (415..430).find(|&x| red(x, 365) > 0).unwrap();
                assert!((start..start + 4).all(|x| red(x, 365) > 0));
                assert!((415..430).all(|x| red(x, 290) == 0));
            }
        }
    }
}
