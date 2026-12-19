use std::io::{Cursor, Write};

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use tempfile::NamedTempFile;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;

fn image(color: [u8; 4]) -> Vec<u8> {
    let mut encoded = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(128, 64, Rgba(color)))
        .write_to(&mut encoded, ImageFormat::Png)
        .unwrap();
    encoded.into_inner()
}

fn jar(entries: &[(&str, &[u8])]) -> NamedTempFile {
    let file = NamedTempFile::new().unwrap();
    let mut archive = ZipWriter::new(file.reopen().unwrap());

    for (name, bytes) in entries {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(bytes).unwrap();
    }

    archive.finish().unwrap();
    file
}

#[test]
fn reads_packaged_logos_without_cropping() {
    let logo = image([19, 23, 47, 255]);
    for (name, metadata) in [
        (
            "fabric.mod.json",
            r#"{"id":"example","icon":"art/logo.png"}"#,
        ),
        (
            "quilt.mod.json",
            r#"{"quilt_loader":{"metadata":{"icon":"art/logo.png"}}}"#,
        ),
        ("META-INF/mods.toml", "[[mods]]\nlogoFile = 'art/logo.png'"),
        (
            "META-INF/neoforge.mods.toml",
            "[[mods]]\nlogoFile = 'art/logo.png'",
        ),
        ("mcmod.info", r#"[{"logoFile":"/art/logo.png"}]"#),
        ("mcmod.info", r#"{"modList":[{"logoFile":"art/logo.png"}]}"#),
    ] {
        let jar = jar(&[(name, metadata.as_bytes()), ("art/logo.png", &logo)]);
        let image = image::load_from_memory(&thumbnail(jar.path()).expect(name))
            .unwrap()
            .to_rgba8();
        assert_eq!(image.dimensions(), (64, 32));
        assert_eq!(image.get_pixel(0, 0).0, [19, 23, 47, 255]);
    }
}

#[test]
fn handles_multiple_resolutions_and_absent_or_broken_icons() {
    let metadata = br#"{"icon":{"16":"small.png","128":"large.png","64":"target.png"}}"#;
    let red = image([255, 0, 0, 255]);
    let blue = image([0, 0, 255, 255]);
    let files = jar(&[
        ("fabric.mod.json", metadata),
        ("small.png", &red),
        ("large.png", &red),
        ("target.png", &blue),
    ]);
    let decoded = image::load_from_memory(&thumbnail(files.path()).unwrap())
        .unwrap()
        .to_rgba8();

    assert_eq!(decoded.get_pixel(0, 0).0, [0, 0, 255, 255]);

    let metadata = br#"{"id":"example","icon":"missing.png"}"#;
    let default = jar(&[
        ("fabric.mod.json", metadata),
        ("assets/example/icon.png", &red),
    ]);
    assert!(thumbnail(default.path()).is_some());

    for bytes in [b"broken".as_slice(), &vec![0; ICON_LIMIT as usize + 1]] {
        let invalid = jar(&[
            ("fabric.mod.json", metadata),
            ("assets/example/icon.png", bytes),
        ]);
        assert!(thumbnail(invalid.path()).is_none());
    }

    assert!(thumbnail(jar(&[("unrelated.png", &red)]).path()).is_none());
}

#[test]
fn picks_artwork_for_the_physical_edge_at_fractional_scale() {
    let metadata = br#"{"icon":{"32":"list.png","40":"missing.png","48":"detail.png"}}"#;
    let small = image([37, 24, 22, 255]);
    let large = image([19, 83, 45, 255]);
    let files = jar(&[
        ("fabric.mod.json", metadata),
        ("list.png", &small),
        ("detail.png", &large),
    ]);

    for (edge, height, expected) in [
        (32, 16, [37, 24, 22, 255]),
        (40, 20, [19, 83, 45, 255]),
        (96, 48, [19, 83, 45, 255]),
    ] {
        let pixels = thumbnail_at(files.path(), edge).unwrap();
        assert_eq!(pixels.dimensions(), (edge, height));
        assert_eq!(pixels.get_pixel(0, 0).0, expected);
    }
}
