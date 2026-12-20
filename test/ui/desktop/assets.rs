use std::io::Cursor;

use super::decode_thumbnail;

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
