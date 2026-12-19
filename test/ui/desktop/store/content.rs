use super::*;

#[test]
fn installed_content_survives_reload_alongside_existing_game_files() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let root = instance.path();
    let resources = root.join("game/resourcepacks");
    let shaders = root.join("game/shaderpacks");

    fs::create_dir_all(&resources)?;
    fs::create_dir_all(&shaders)?;
    fs::write(resources.join("Texture.zip"), b"existing pack")?;
    fs::create_dir(shaders.join("Unpacked"))?;
    fs::create_dir(shaders.join("Unpacked/shaders"))?;

    let record: ContentRecord = serde_json::from_value(serde_json::json!({
        "kind": "shader",
        "folder": "resource_packs",
        "name": "Core shader",
        "filename": "Core shader.zip",
        "release": {"project_id": "Content1", "version_id": "ContentV1", "version": "1.0"}
    }))?;
    let stage = |record: ContentRecord| -> Result<StagedContent> {
        let directory = tempfile::tempdir_in(root)?;
        fs::write(directory.path().join(&record.filename), b"downloaded pack")?;
        Ok(StagedContent { directory, record })
    };

    let mut collision = record.clone();

    collision.filename = "Texture.zip".into();
    assert!(install_content(root, stage(collision)?).is_err());
    assert_eq!(fs::read(resources.join("Texture.zip"))?, b"existing pack");
    assert_eq!(install_content(root, stage(record.clone())?)?, record);
    assert!(install_content(root, stage(record.clone())?).is_err());

    let installed = installed_content(root, &[])?;
    assert!(installed.contains(&record));
    assert!(
        installed
            .iter()
            .any(|item| item.kind == ContentKind::ResourcePack
                && item.name == "Texture"
                && item.release.is_none())
    );
    assert!(installed.iter().any(|item| item.kind == ContentKind::Shader
        && item.name == "Unpacked"
        && item.release.is_none()));
    drop(remove_content(root, &record)?);
    assert!(!resources.join(&record.filename).exists());
    assert_eq!(installed_content(root, &[])?.len(), 2);

    Ok(())
}

#[test]
fn data_pack_installation_and_removal_are_scoped_to_each_world() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let root = instance.path();

    for name in [Some("Alpha"), Some("Beta"), None] {
        if let Some(name) = name {
            let world = root.join("game/saves").join(name);
            fs::create_dir_all(&world)?;
            fs::write(world.join("level.dat"), b"world")?;
        }

        let record: ContentRecord = serde_json::from_value(serde_json::json!({
            "kind": "data_pack",
            "folder": "data_packs",
            "world": name,
            "name": "Shared data pack",
            "filename": "Data.zip",
            "release": {"project_id": "Data1", "version_id": "DataV1", "version": "1.0"}
        }))?;
        let directory = tempfile::tempdir_in(root)?;
        fs::write(directory.path().join(&record.filename), b"data pack")?;
        assert_eq!(
            install_content(
                root,
                StagedContent {
                    directory,
                    record: record.clone()
                }
            )?,
            record
        );
    }

    let worlds = super::super::installed_worlds(root)?;
    let installed = installed_content(root, &worlds)?;
    assert_eq!(installed.len(), 3);
    let alpha = installed
        .iter()
        .find(|pack| pack.world.as_deref() == Some("Alpha"))
        .unwrap();
    drop(remove_content(root, alpha)?);
    assert!(!root.join("game/saves/Alpha/datapacks/Data.zip").exists());
    assert!(root.join("game/saves/Beta/datapacks/Data.zip").is_file());
    assert!(root.join("game/datapacks/Data.zip").is_file());
    assert_eq!(installed_content(root, &worlds)?.len(), 2);

    Ok(())
}
