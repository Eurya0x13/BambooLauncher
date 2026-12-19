use super::*;
use image::Rgba;

#[test]
fn custom_first_frame_accepts_only_a_complete_preview_of_the_current_png() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wallpaper.png");
    let first = RgbaImage::from_pixel(63, 41, Rgba([21, 42, 36, 128]));

    first.save(&path).unwrap();
    assert!(first_frame(Some(&path), 0).is_none());
    let (decoded, pending) = open_managed(&path, true).unwrap();
    assert_eq!(decoded, first);
    pending.unwrap().write(&decoded).unwrap();
    let hit = first_frame(Some(&path), 0).unwrap();
    assert_eq!(&hit.as_bytes(0).unwrap()[..4], &[36, 42, 21, 128]);
    assert!(open_managed(&path, false).unwrap().1.is_none());

    let second = RgbaImage::from_fn(800, 450, |x, y| Rgba([x as u8, y as u8, 83, 255]));
    second.save(&path).unwrap();
    assert!(first_frame(Some(&path), 0).is_none());
    save(&second, &path).unwrap();
    let updated = first_frame(Some(&path), 0).unwrap();
    assert!(updated.size(0).width.0 <= 256);
    let cache = dir.path().join("wallpaper-preview-v1.rgba");
    File::options()
        .write(true)
        .open(cache)
        .unwrap()
        .set_len(28)
        .unwrap();
    assert!(first_frame(Some(&path), 0).is_none());
    assert_eq!(open_managed(&path, true).unwrap().0, second);
}

#[test]
fn strong_blur_softens_stripes_and_zero_restores_full_detail() {
    let image = RgbaImage::from_fn(512, 256, |x, _| {
        let v = if x % 32 < 16 { 0 } else { 255 };
        Rgba([v, 100, 50, 255])
    });
    let blurred = render(&image, 24);
    let size = blurred.size(0);

    assert_eq!(size.width.0 * 256, size.height.0 * 512);
    let bytes = blurred.as_bytes(0).unwrap();
    let middle = (size.height.0 as usize / 2) * size.width.0 as usize * 4;
    let values = bytes[middle + 16 * 4..middle + (size.width.0 as usize - 16) * 4]
        .chunks_exact(4)
        .map(|c| c[2]);

    assert!(values.clone().max().unwrap() - values.min().unwrap() < 24);
    let sharp = render(&image, 0);
    assert_eq!(sharp.size(0).width.0, 512);
    assert_eq!(
        &sharp.as_bytes(0).unwrap()[16 * 4..17 * 4],
        &[50, 100, 255, 255]
    );
}
