use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(w, h, image::Rgba([20, 44, 60, 255]))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn skin_validation_and_rename_do_not_change_other_profiles() -> Result<()> {
    for invalid in [
        vec![],
        png(64, 63),
        png(128, 128),
        vec![0; MAX as usize + 1],
    ] {
        assert!(Skin::new(&invalid, Model::Classic).is_err());
    }

    assert!(Skin::new(&png(64, 32), Model::Slim).is_err());
    assert!(Skin::new(&png(64, 32), Model::Classic).is_ok());
    let mut bytes = png(64, 64);
    bytes.extend(b"trailing");
    let skin = Skin::new(&bytes, Model::Slim)?;
    let mut users = store::Accounts::default();
    let id = users.add("Alice")?;

    users.add("Bob")?;
    users.set_skin(id, Some(skin))?;
    users.set_cape(id, Some(Uuid::nil()))?;
    let mut users: store::Accounts = serde_json::from_slice(&serde_json::to_vec(&users)?)?;
    let new = users.rename(id, "AliceX")?;
    let skin = users.profiles[0].skin.as_ref().unwrap();

    assert_eq!(skin.model, Model::Slim);
    assert_eq!(skin.pixels()?, png(64, 64));
    assert!(users.profiles[1].skin.is_none());
    users.set_skin(new, None)?;
    assert_eq!(users.profiles[0].cape, Some(Uuid::nil()));
    assert!(users.profiles[1].cape.is_none());
    assert!(users.profiles[0].skin.is_none());

    Ok(())
}

#[test]
fn multipart_upload_and_active_cape_follow_services_contract() -> Result<()> {
    let skin = Skin::new(&png(64, 64), Model::Slim)?;
    let body = multipart(&skin, "test")?;
    assert!(body.starts_with(
        b"--test\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\nslim\r\n"
    ));
    assert!(body.ends_with(b"\r\n--test--\r\n"));
    let data = skin.pixels()?;
    assert!(body.windows(data.len()).any(|chunk| chunk == data));
    let profile: Wardrobe = serde_json::from_value(serde_json::json!({
      "id":"12345678123412341234123456789012",
      "capes":[{"id":Uuid::from_u128(25),"state":"ACTIVE","alias":"Test"}],
      "skins":[{"variant":"SLIM","state":"ACTIVE"}]
    }))?;
    assert!(profile.capes[0].active());
    assert_eq!(profile.active_model(), Some(Model::Slim));

    Ok(())
}

#[test]
fn online_changes_target_the_correct_resource_with_private_authorization() -> Result<()> {
    let cape = Uuid::from_u128(123);
    for (change, method, path) in [
        (Change::Hide, "DELETE", "/capes/active"),
        (Change::Reset, "DELETE", "/skins/active"),
        (Change::Wear(cape), "PUT", "/capes/active"),
        (
            Change::Upload(Skin::new(&png(64, 64), Model::Classic)?),
            "POST",
            "/skins",
        ),
    ] {
        let request = change_request("fixture", change)?;
        let body = request.body().and_then(|b| b.as_bytes()).unwrap_or(&[]);
        assert_eq!(request.method(), method);
        assert_eq!(request.url().as_str(), format!("{PROFILE}{path}"));
        assert!(request.headers()["Authorization"].is_sensitive());
        assert_eq!(request.headers()["Authorization"], "Bearer fixture");

        match method {
            "DELETE" => assert!(body.is_empty()),
            "PUT" => assert_eq!(
                serde_json::from_slice::<serde_json::Value>(body)?,
                serde_json::json!({"capeId":cape})
            ),
            _ => {
                let boundary = request.headers()["Content-Type"]
                    .to_str()?
                    .strip_prefix("multipart/form-data; boundary=")
                    .unwrap();
                assert!(body.starts_with(format!("--{boundary}\r\n").as_bytes()));
                assert!(body.ends_with(format!("--{boundary}--\r\n").as_bytes()));
            }
        }
    }

    Ok(())
}

#[test]
fn local_agent_uses_only_bundled_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let assets = root.path().join("assets");
    let pixels = png(64, 64);
    let skin = Skin::new(&pixels, Model::Slim)?;
    let agent = local_agent(Uuid::nil(), root.path(), &assets, &skin, None)?;

    assert!(fs::read(agent.jar)?.starts_with(b"PK"));
    let url = url::Url::parse(
        agent.properties[0]
            .strip_prefix("-Dbamboo.skin.url=")
            .unwrap(),
    )?;
    assert_eq!(fs::read(url.to_file_path().unwrap())?, pixels);
    assert_eq!(agent.properties[2], "-Dbamboo.skin.model=slim");
    let mut lengths = Vec::new();
    for bucket in fs::read_dir(assets.join("skins"))? {
        for file in fs::read_dir(bucket?.path())? {
            let entry = file?;
            lengths.push(entry.file_name().len());
            assert_eq!(fs::read(entry.path())?, pixels);
        }
    }

    lengths.sort();
    assert_eq!(lengths, [40, 64]);
    let cape = png(64, 32);
    let agent = local_agent(Uuid::nil(), root.path(), &assets, &skin, Some(&cape))?;
    let url = url::Url::parse(
        agent.properties[3]
            .strip_prefix("-Dbamboo.cape.url=")
            .unwrap(),
    )?;

    assert_eq!(fs::read(url.to_file_path().unwrap())?, cape);

    Ok(())
}

#[test]
fn wardrobe_cache_is_private_scoped_and_recoverable() -> Result<()> {
    let root = tempfile::tempdir()?;
    let id = Uuid::from_u128(7);
    let other = Uuid::from_u128(8);
    let profile: Wardrobe = serde_json::from_value(serde_json::json!({
        "id":id, "accessToken":"secret",
        "skins":[{"variant":"SLIM","state":"ACTIVE","url":"http://textures.minecraft.net/texture/abc123"}],
        "capes":[{"id":other,"state":"ACTIVE","alias":"Example","url":"https://example.com/?secret"}]
    }))?;

    profile.persist(root.path())?;
    let path = wardrobe_path(root.path(), id);
    let bytes = fs::read_to_string(&path)?;
    assert!(!bytes.contains("secret"));
    assert!(bytes.contains("https://textures.minecraft.net/texture/abc123"));
    assert_eq!(
        read_cached(root.path(), id).unwrap().active_model(),
        Some(Model::Slim)
    );
    fs::copy(&path, wardrobe_path(root.path(), other))?;
    assert!(read_cached(root.path(), other).is_none());
    fs::write(&path, b"broken")?;
    assert!(read_cached(root.path(), id).is_none());
    forget_wardrobe(root.path(), id);
    assert!(!path.exists());

    Ok(())
}

#[test]
fn offline_launch_matches_preview_for_defaults_and_custom_pixels() -> Result<()> {
    let root = tempfile::tempdir()?;
    let assets = root.path().join("assets");
    for (name, model, custom) in [
        ("TestSkin77", Model::Classic, false),
        ("TestSkin17", Model::Slim, false),
        ("TestSkin77", Model::Slim, true),
    ] {
        let mut profile = super::super::OfflineProfile::new(name)?;
        let expected = if custom {
            let skin = Skin::new(&png(64, 64), model)?;
            profile.skin = Some(skin.clone());
            skin
        } else {
            Skin::builtin(model)?
        };
        let id = profile.uuid;
        let agent = profile_agent(profile, root.path(), &assets)?;
        let path = url::Url::parse(
            agent.properties[0]
                .strip_prefix("-Dbamboo.skin.url=")
                .unwrap(),
        )?
        .to_file_path()
        .unwrap();
        assert_eq!(fs::read(path)?, expected.pixels()?);
        assert_eq!(agent.properties[1], format!("-Dbamboo.skin.uuid={id}"));
        assert_eq!(
            agent.properties[2],
            format!("-Dbamboo.skin.model={}", model.value())
        );
        assert_eq!(agent.properties.len(), 3);
    }
    Ok(())
}
