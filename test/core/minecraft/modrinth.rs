use super::*;

#[test]
fn summarizes_known_releases_without_bridging_missing_versions() {
    let names = [
        "1.20", "1.20.1", "1.20.2", "1.20.3", "1.20.4", "1.21", "26.1",
    ];
    let catalog = GameVersions {
        names: names.map(String::from).to_vec(),
        releases: names.map(String::from).to_vec(),
        special: HashMap::new(),
    };
    let supported = ["1.20.4", "1.20", "1.20.1", "1.20.3", "24w10a", "1.20.4"].map(String::from);

    assert_eq!(
        catalog.supported_labels(&supported).releases,
        ["1.20–1.20.1", "1.20.3–1.20.4"]
    );
    assert_eq!(
        GameVersions::default()
            .supported_labels(&supported)
            .releases,
        &supported[..4]
    );
}

#[test]
fn classifies_special_versions_even_before_loading_the_catalog() {
    let supported = [
        "1.20.3-pre1",
        "26.4-pre-release-1",
        "1.20.5-rc1",
        "26.3-release-candidate-2",
        "23w31a",
        "26.4-snapshot-10",
        "24w14potato",
        "1.RV-Pre1",
        "b1.7.3",
    ]
    .map(String::from);
    let summary = GameVersions::default().supported_labels(&supported);
    assert!(summary.releases.is_empty());

    for (kind, entries) in [
        (SpecialVersionKind::Preview, &supported[..2]),
        (SpecialVersionKind::Candidate, &supported[2..4]),
        (SpecialVersionKind::Snapshot, &supported[4..6]),
        (SpecialVersionKind::April, &supported[6..8]),
        (SpecialVersionKind::Legacy, &supported[8..]),
    ] {
        assert_eq!(summary.special[&kind], entries);
    }
}

#[test]
fn checks_the_exact_minecraft_and_loader_pair_and_selects_an_installable_jar() -> Result<()> {
    let version: Version = serde_json::from_value(serde_json::json!({
        "id": "Version1",
        "project_id": "TestMod1",
        "version_number": "1.0",
        "version_type": "release",
        "date_published": "2026-01-01T00:00:00Z",
        "loaders": ["fabric", "quilt"],
        "game_versions": ["1.20.1"],
        "files": [
            {"filename": "../test.jar", "primary": true, "size": 5,
              "url": "https://cdn.modrinth.com/data/test.jar", "hashes": {"sha1": "a".repeat(40)}},
            {"filename": "test-sources.jar", "primary": false, "size": 5,
              "url": "https://cdn.modrinth.com/data/test-sources.jar",
              "hashes": {"sha1": "a".repeat(40)}},
            {"filename": "test.jar", "primary": false, "size": 5,
              "url": "https://cdn.modrinth.com/data/test.jar", "hashes": {"sha1": "a".repeat(40)}}
        ]
    }))?;
    assert!(version.compatible("1.20.1", Loader::Fabric));
    assert!(version.compatible("1.20.1", Loader::Quilt));
    assert!(!version.compatible("1.20.1", Loader::Forge));
    assert!(!version.compatible("1.20.1", Loader::Vanilla));
    assert!(!version.compatible("1.20.2", Loader::Fabric));
    assert_eq!(version.main_file().unwrap().filename, "test.jar");

    Ok(())
}

#[test]
fn checks_content_game_versions_and_selects_the_primary_pack_zip() -> Result<()> {
    let version: Version = serde_json::from_value(serde_json::json!({
        "id": "ContentV1",
        "project_id": "Content1",
        "version_number": "1.0",
        "version_type": "release",
        "date_published": "2026-01-01T00:00:00Z",
        "loaders": ["minecraft"],
        "game_versions": ["1.20.1", "1.20.2"],
        "files": [
            {"filename": "fallback.zip", "primary": false, "size": 128,
              "url": "https://cdn.modrinth.com/data/fallback.zip",
              "hashes": {"sha1": "a".repeat(40)}},
            {"filename": "材质.ZIP",
            "primary": true,
            "size": 128,
            "file_type": "required-resource-pack",
              "url": "https://cdn.modrinth.com/data/texture.zip",
              "hashes": {"sha1": "a".repeat(40)}}
        ]
    }))?;
    assert!(version.supports_game("1.20.1"));
    assert!(version.supports_game("1.20.2"));
    assert!(!version.supports_game("1.20"));
    let file = version
        .download_file(ProjectType::Content(ContentKind::ResourcePack))
        .unwrap();
    assert_eq!(file.filename, "材质.ZIP");
    assert_eq!(
        version
            .download_file(ProjectType::Content(ContentKind::Shader))
            .unwrap()
            .filename,
        "fallback.zip"
    );
    assert!(!valid_zip_name("CON.zip"));
    assert!(!valid_zip_name("folder/pack.zip"));
    assert!(!valid_zip_name("材质.zip "));
    assert!(!valid_zip_name("xyz"));

    Ok(())
}

#[test]
fn resolves_installed_mod_pages_from_platform_ids_and_file_matches() {
    let mut record = ModRecord::local("renamed.jar");
    assert_eq!(record.project_url(None), None);
    assert_eq!(
        record.project_url(Some("Wb5oqrBJ")).as_deref(),
        Some("https://modrinth.com/mod/Wb5oqrBJ")
    );

    record.project_id = "AABB0011".into();
    assert_eq!(
        record.project_url(None).as_deref(),
        Some("https://modrinth.com/mod/AABB0011")
    );
    assert_eq!(
        record.project_url(Some("Wb5oqrBJ")).as_deref(),
        Some("https://modrinth.com/mod/Wb5oqrBJ")
    );

    record.project_id = "curseforge:238222".into();
    assert_eq!(
        record.project_url(Some("Wb5oqrBJ")).as_deref(),
        Some("https://www.curseforge.com/projects/238222")
    );

    for id in [
        "curseforge-preview:238222",
        "curseforge:0",
        "curseforge:foo",
        "../wrong",
        "https://example.com",
        "",
    ] {
        record.project_id = id.into();
        assert_eq!(record.project_url(None), None);
    }
}

#[test]
#[ignore = "requires access to the public Modrinth search endpoint"]
fn pack_catalog_resolves_requested_releases_without_initial_suggestions() -> Result<()> {
    let games = ["1.21.4".to_owned(), "1.20.1".to_owned()];
    let available = pack_game_versions(None, &games, false)?;
    assert!(games.iter().all(|game| available.contains(game)));
    Ok(())
}

#[test]
fn cached_artwork_is_centered_bounded_and_never_upscaled() {
    let wide = image::RgbaImage::from_fn(1024, 512, |x, _| {
        let center = (256..768).contains(&x);
        image::Rgba([if center { 255 } else { 0 }, 0, 0, 255])
    });
    let source = icon_source(wide.into(), 192);
    assert_eq!(source.as_bytes().len(), 192 * 192 * 4);
    assert!(source.as_rgba8().unwrap().pixels().all(|p| p[0] == 255));

    let small = icon_source(image::DynamicImage::new_rgba16(16, 16), 192);
    assert_eq!(small.as_bytes().len(), 16 * 16 * 4);
}

#[test]
fn desktop_artwork_keeps_native_detail_up_to_256_and_releases_16_bit_pixels() {
    let limit = crate::images::MAX_ICON_EDGE;
    assert_eq!(limit, 256);

    for edge in [193, limit, limit + 1] {
        let pixel = image::Rgba([0x1111u16, 0x7777, 0xffff, 0x8080]);
        let original = image::ImageBuffer::from_pixel(edge, edge, pixel);
        let bytes = crate::images::png(original.into()).expect("encode 16-bit PNG");
        let decoded = crate::images::decode(&bytes).expect("decode project icon");
        assert_eq!(decoded.color(), image::ColorType::Rgba16);

        let source = icon_source(decoded, limit);
        let rgba = source.as_rgba8().expect("cache only 8-bit RGBA artwork");
        let expected = edge.min(limit);
        assert_eq!(rgba.dimensions(), (expected, expected));
        assert_eq!(rgba.as_raw().len(), (expected * expected * 4) as usize);
        assert_eq!(rgba.get_pixel(0, 0).0, [17, 119, 255, 128]);
    }
}
