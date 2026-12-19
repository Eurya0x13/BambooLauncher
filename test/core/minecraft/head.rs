use super::*;
use image::Rgba;
use serde_json::json;

fn head(image: &RgbaImage) -> RgbaImage {
    image::load_from_memory(&render(image).unwrap())
        .unwrap()
        .to_rgba8()
}

#[test]
fn head_uses_directional_uv_and_a_larger_translucent_hat() {
    let mut skin = RgbaImage::new(64, 64);
    for y in 0..8 {
        for x in 0..8 {
            skin.put_pixel(8 + x, 8 + y, Rgba([200, (x * 20) as u8, 0, 255]));
            skin.put_pixel(16 + x, 8 + y, Rgba([0, 200, 0, 255]));
            skin.put_pixel(8 + x, y, Rgba([0, 0, 200, 255]));
        }
    }

    let plain = head(&skin);
    assert_eq!(plain.dimensions(), (EDGE, EDGE));
    assert_eq!(plain.get_pixel(0, 0)[3], 0);
    assert_eq!(plain.get_pixel(40, 60)[0], 200);
    assert!(plain.get_pixel(20, 60)[1] < plain.get_pixel(58, 60)[1]);
    assert_eq!(plain.get_pixel(86, 60).0, [0, 154, 0, 255]);
    assert_eq!(plain.get_pixel(56, 23).0, [0, 0, 212, 255]);

    for y in 8..16 {
        for x in 40..48 {
            skin.put_pixel(x, y, Rgba([0, 0, 200, 128]));
        }
    }

    let layered = head(&skin);
    let mixed = layered.get_pixel(40, 60);
    assert!(mixed[0].abs_diff(100) <= 2 && mixed[2].abs_diff(100) <= 2);
    assert!(
        layered
            .pixels()
            .zip(plain.pixels())
            .any(|(a, b)| a[3] > 100 && b[3] == 0)
    );
    assert_eq!(layered.get_pixel(86, 60), plain.get_pixel(86, 60));
}

#[test]
fn legacy_opaque_padding_is_not_a_hat() {
    let mut src = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 255]));
    for row in 8..16 {
        for col in 8..16 {
            src.put_pixel(col, row, Rgba([255, 180, 120, 255]));
        }
    }

    assert_eq!(head(&src).get_pixel(40, 60).0, [255, 180, 120, 255]);
}

#[test]
fn profile_texture_is_bound_to_role_and_origin() {
    let id = Uuid::from_u128(5);
    let server = "https://skin.example.org/api/";
    let profile = |url: &str| {
        json!({"id":id.simple().to_string(),"properties":[{"name":"textures","value":
        STANDARD.encode(json!({"profileId":id,"textures":{"SKIN":{"url":url}}}).to_string())}]})
    };
    let official = profile("http://textures.minecraft.net/texture/abcd");

    assert_eq!(
        texture_url(MOJANG, id, &official)
            .flatten()
            .unwrap()
            .scheme(),
        "https"
    );
    assert!(texture_url(server, Uuid::nil(), &official).is_none());
    assert!(texture_url(server, id, &profile("https://skin.example.org/textures/a")).is_some());

    for url in [
        "file:///tmp/avatar.png",
        "https://other.example.org/texture/a",
        "http://skin.example.org/avatar",
        "https://textures.minecraft.net/other",
    ] {
        assert!(texture_url(server, id, &profile(url)).is_none());
    }
}

#[test]
fn default_heads_are_stable_and_use_complete_steve_and_alex_textures() -> Result<()> {
    let steve = Skin::builtin(Model::Classic)?;
    let alex = Skin::builtin(Model::Slim)?;

    for skin in [&steve, &alex] {
        assert_eq!(skin.rgba()?.dimensions(), (64, 64));
    }

    assert_ne!(steve.portrait()?, alex.portrait()?);
    assert_eq!(fallback(Uuid::from_u128(2))?, steve.portrait()?);
    assert_eq!(fallback(Uuid::from_u128(1))?, alex.portrait()?);
    assert_eq!(fallback(Uuid::from_u128(1 << 32))?, alex.portrait()?);

    Ok(())
}

#[test]
fn official_head_reuses_disk_until_texture_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = path(dir.path(), Uuid::nil());
    let url = checked_texture_url(MOJANG, "https://textures.minecraft.net/texture/aa").unwrap();
    let next = checked_texture_url(MOJANG, "https://textures.minecraft.net/texture/bb").unwrap();
    let classic = Skin::builtin(Model::Classic)?;
    let slim = Skin::builtin(Model::Slim)?;
    let png = remote(dir.path(), &file, url.clone(), |_| classic.pixels().ok()).unwrap();

    assert_eq!(png, classic.portrait()?);
    assert_eq!(
        cached_texture(
            dir.path(),
            url.clone(),
            |_| None,
            |bytes| Skin::new(bytes, Model::Classic).ok()
        ),
        Some(classic.clone())
    );
    assert_eq!(
        remote(dir.path(), &file, url, |_| panic!(
            "unchanged texture fetched"
        )),
        Some(png.clone())
    );
    assert!(remote(dir.path(), &file, next.clone(), |_| None).is_none());
    assert!(remote(dir.path(), &file, next.clone(), |_| Some(vec![0])).is_none());
    assert_eq!(read(&file).unwrap().1, png);
    assert_eq!(
        remote(dir.path(), &file, next, |_| slim.pixels().ok()),
        Some(slim.portrait()?)
    );
    assert_eq!(read(&file).unwrap().1, slim.portrait()?);
    let other = path(dir.path(), Uuid::from_u128(23));
    let next = official_url("http://textures.minecraft.net/texture/bb").unwrap();
    assert_eq!(
        remote(dir.path(), &other, next, |_| panic!(
            "shared texture fetched twice"
        )),
        Some(slim.portrait()?)
    );

    Ok(())
}

#[test]
fn external_same_url_can_change_without_leaking_query_to_disk() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = path(dir.path(), Uuid::nil());
    let url = Url::parse("https://skin.example.org/current?key=private")?;

    for model in [Model::Classic, Model::Slim] {
        let skin = Skin::builtin(model)?;
        assert_eq!(
            remote(dir.path(), &file, url.clone(), |_| skin.pixels().ok()),
            Some(skin.portrait()?)
        );
        assert!(!fs::read_to_string(&file)?.contains("private"));
        assert!(!dir.path().join("cache/textures").exists());
    }

    Ok(())
}

#[test]
fn offline_cache_handles_corruption_reset_and_removal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let id = Uuid::nil();
    let file = path(dir.path(), id);
    let skin = Skin::builtin(Model::Slim)?;
    let custom = skin.portrait()?;

    assert_eq!(local(&file, id, Some(&skin)), Some(custom.clone()));
    fs::write(&file, b"damaged")?;
    assert_eq!(local(&file, id, Some(&skin)), Some(custom.clone()));
    assert_eq!(read(&file).unwrap().1, custom);
    assert_eq!(local(&file, id, None), Some(fallback(id)?));
    forget(dir.path(), id);
    assert!(!file.exists());

    Ok(())
}

#[test]
fn wardrobe_texture_cache_reuses_valid_pixels_and_repairs_corrupt_files() {
    let root = tempfile::tempdir().unwrap();
    let url = checked_texture_url(MOJANG, "https://textures.minecraft.net/texture/abc123").unwrap();
    let decode = |bytes: &[u8]| (bytes == b"pixels").then_some(1);
    let fetch = |_| Some(b"pixels".to_vec());

    assert_eq!(
        cached_texture(root.path(), url.clone(), fetch, decode),
        Some(1)
    );
    assert_eq!(
        cached_texture(root.path(), url.clone(), |_| panic!("cache miss"), decode),
        Some(1)
    );
    let file = fs::read_dir(root.path().join("cache/textures"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(file, b"bad").unwrap();
    assert_eq!(cached_texture(root.path(), url, fetch, decode), Some(1));
}
