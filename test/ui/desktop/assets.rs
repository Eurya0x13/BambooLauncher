use std::io::Cursor;

use super::{decode_thumbnail, icon_source, images};
use image::{DynamicImage, Rgba, RgbaImage};

#[test]
fn local_icon_is_center_cropped_and_invalid_files_are_rejected() {
    let mut jpeg = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(32, 16)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .expect("create a JPEG fixture");
    let mut gif = Vec::new();
    let frame = |color| image::Frame::new(image::RgbaImage::from_pixel(8, 4, image::Rgba(color)));
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
        encoder.encode_frame(frame([255, 0, 0, 255])).unwrap();
        encoder.encode_frame(frame([0, 0, 255, 255])).unwrap();
    }
    let formats: [&[u8]; 4] = [
        jpeg.get_ref(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../ui/assets/desktop/version-release.png"
        )),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../ui/assets/desktop/project-sodium.webp"
        )),
        &gif,
    ];

    for bytes in formats {
        let icon = decode_thumbnail(bytes, 192, 192).expect("decode a supported image");
        let icon = image::load_from_memory(&icon.bytes).unwrap();
        assert_eq!((icon.width(), icon.height()), (192, 192));
    }

    let first = decode_thumbnail(&gif, 32, 32).unwrap();
    let first = image::load_from_memory(&first.bytes).unwrap().into_rgba8();
    assert_eq!(first.get_pixel(0, 0).0, [255, 0, 0, 255]);
    assert!(decode_thumbnail(b"not an image", 192, 192).is_none());
}

#[test]
fn extreme_icon_sources_keep_the_center_before_resampling() {
    for (w, h) in [(8192, 1), (1, 8192), (8191, 3), (3, 8191)] {
        let pixels = RgbaImage::from_fn(w, h, |x, y| {
            if x.abs_diff(w / 2) <= 3 && y.abs_diff(h / 2) <= 3 {
                Rgba([72, 96, 144, 128])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let source = DynamicImage::ImageRgba8(pixels);
        let bounded = icon_source(source.clone());
        assert!(bounded.width().max(bounded.height()) <= 9);
        let bytes = images::png(source).unwrap();
        let icon = images::decode(&decode_thumbnail(&bytes, 192, 192).unwrap().bytes)
            .unwrap()
            .into_rgba8();
        assert_eq!(icon.dimensions(), (192, 192));
        assert_eq!(icon.get_pixel(96, 96).0, [72, 96, 144, 128]);
    }
}

#[test]
fn ordinary_instance_icons_match_the_previous_thumbnail() {
    let source = RgbaImage::from_fn(81, 48, |x, y| Rgba([x as u8, y as u8, 90, 120]));
    let bytes = images::png(DynamicImage::ImageRgba8(source)).unwrap();
    assert_eq!(
        decode_thumbnail(&bytes, 192, 192).unwrap().bytes,
        images::thumbnail_png(&bytes, 192, 192).unwrap()
    );
}
