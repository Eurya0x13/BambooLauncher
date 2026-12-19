use super::*;
use image::Rgba;

const RED: Rgba<u8> = Rgba([230, 10, 10, 255]);
const BLUE: Rgba<u8> = Rgba([10, 10, 230, 255]);

#[test]
fn slim_arms_independent_limbs_and_overlay() {
    let mut src = RgbaImage::new(64, 64);
    src.put_pixel(44, 20, RED);
    src.put_pixel(36, 52, BLUE);
    src.put_pixel(51, 20, BLUE);
    src.put_pixel(20, 20, RED);
    src.put_pixel(20, 36, Rgba([10, 10, 230, 128]));
    let views = render(&src, Model::Slim);
    assert_eq!(views[(0, 8)][3], 0);
    assert_eq!(views[(1, 8)], RED);
    assert_eq!(views[(12, 8)], BLUE);
    assert_eq!(views[(36, 8)], BLUE);
    assert_eq!(views[(15, 8)][3], 0);
    assert!((118..=121).contains(&views[(4, 8)][0]));
    assert!((118..=121).contains(&views[(4, 8)][2]));
}

#[test]
fn legacy_limbs_mirror_and_opaque_hat_is_ignored() {
    let mut src = RgbaImage::from_pixel(64, 32, BLUE);
    src.put_pixel(8, 8, RED);
    src.put_pixel(44, 20, RED);
    src.put_pixel(4, 20, RED);
    let views = render(&src, Model::Classic);
    for point in [(4, 0), (0, 8), (15, 8), (4, 20), (11, 20)] {
        assert_eq!(views[point], RED);
    }
}

#[test]
fn cape_thumbnail_is_separate_from_the_skin_back() {
    let src = RgbaImage::from_pixel(64, 64, RED);
    let mut cape = RgbaImage::new(64, 32);
    cape.put_pixel(1, 1, BLUE);
    cape.put_pixel(10, 16, BLUE);
    let png = CapeTexture(cape).thumbnail().unwrap();
    let thumbnail = image::load_from_memory(&png).unwrap().into_rgba8();
    assert_eq!(thumbnail.dimensions(), (60, 96));
    assert_eq!(thumbnail[(0, 0)], BLUE);
    assert_eq!(thumbnail[(59, 95)], BLUE);
    let views = render(&src, Model::Classic);
    assert_eq!(views[(28, 8)], RED);
    assert_eq!(views[(3, 8)], RED);
}
