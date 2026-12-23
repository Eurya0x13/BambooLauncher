use super::*;

#[test]
fn existing_vanilla_records_load_without_loader_fields() -> Result<()> {
    let record: Record = serde_json::from_str(
        r#"{
            "name":"Original","version":"1.21.11","kind":"release","required_java":21,
            "jvm":null,"args":"","icon":"auto"
        }"#,
    )?;
    assert_eq!(record.loader, Loader::Vanilla);
    assert!(record.build.is_none());
    assert!(record.launch_version.is_none());
    assert_eq!(record.game_location, GameLocation::Isolated);
    assert!(record.options.is_none());

    Ok(())
}

#[test]
fn home_preference_follows_the_directory_across_session_ids() -> Result<()> {
    let root = tempfile::tempdir()?;
    let preference = root.path().join(HOME_INSTANCE_FILE);
    let mut library = Library::default();

    for name in ["Other", "Pinned"] {
        let mut instance = Instance::new(
            library.allocate_id(),
            name.into(),
            "1.21.4".into(),
            Loader::Vanilla,
            None,
        );
        instance.directory = Some(root.path().join(name));
        library.instances.push(instance);
    }

    let pinned = &library.instances[1];
    write(&preference, &pinned.directory.as_deref().unwrap())?;
    assert_eq!(home_instance(&library, &preference), Some(pinned.id));

    library.instances.pop();
    assert_eq!(
        home_instance(&library, &preference),
        Some(library.instances[0].id)
    );

    Ok(())
}

#[test]
fn instance_removal_respects_the_game_directory_locks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("instance");
    let save = directory.join("game/saves/world/level.dat");

    fs::create_dir_all(save.parent().unwrap())?;
    fs::write(&save, b"keep this save")?;
    let mut library = Library::default();
    let mut instance = Instance::new(
        library.allocate_id(),
        "World".into(),
        "1.21.4".into(),
        Loader::Vanilla,
        None,
    );
    instance.directory = Some(directory.clone());

    let preparing = minecraft::game_directory::lock(&directory)?;
    assert!(remove(&instance).is_err());
    drop(preparing);
    let running = lock(&directory.join(minecraft::settings::GAME_USE_LOCK))?;
    assert!(remove(&instance).is_err());
    assert_eq!(fs::read(&save)?, b"keep this save");
    drop(running);

    remove(&instance)?;
    assert!(!directory.exists());

    Ok(())
}

#[test]
fn loader_change_reuses_the_instance_and_preserves_existing_config() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("instance");
    let save = directory.join("game/saves/example/level.dat");
    let mod_file = directory.join("game/mods/example.jar.disabled");

    fs::create_dir_all(save.parent().unwrap())?;
    fs::create_dir_all(mod_file.parent().unwrap())?;
    fs::write(&save, b"world data")?;
    fs::write(&mod_file, b"mod data")?;
    let original = serde_json::json!({
        "name": "Original",
        "version": "1.20.1",
        "kind": "release",
        "required_java": 17,
        "jvm": 17,
        "args": "-Dkeep=true",
        "icon": "bamboo",
        "extra": { "keep": true },
    });
    let file = directory.join(CONFIG_FILE);
    write(&file, &original)?;
    let mut instance = Instance::new(1, "Original".into(), "1.20.1".into(), Loader::Vanilla, None);
    instance.directory = Some(directory.clone());
    let loader = LoaderSelection {
        loader: Loader::Fabric,
        build: "0.20.1".into(),
        java: None,
    };
    let version = InstalledVersion {
        required_java: Some(17),
        launch_version: "fabric-loader-0.20.1-1.20.1".into(),
    };

    let active = lock(&directory.join(minecraft::settings::GAME_USE_LOCK))?;

    assert!(save_loader_change(&instance, Some(&loader), &version).is_err());
    assert_eq!(
        serde_json::from_reader::<_, serde_json::Value>(File::open(&file)?)?,
        original
    );
    drop(active);

    save_loader_change(&instance, Some(&loader), &version)?;
    let saved: serde_json::Value = serde_json::from_reader(File::open(&file)?)?;
    let mut expected = original;
    expected["loader"] = serde_json::json!("Fabric");
    expected["build"] = serde_json::json!(loader.build);
    expected["launch_version"] = serde_json::json!(version.launch_version);
    assert_eq!(saved, expected);
    assert!(
        save_settings(
            &instance,
            "New name",
            &InstanceOptions::default(),
            &InstanceIcon::Auto
        )
        .is_err()
    );

    instance.loader = Loader::Fabric;
    instance.build = Some(loader.build);
    instance.launch_version = Some(version.launch_version);
    save_loader_change(
        &instance,
        None,
        &InstalledVersion {
            required_java: Some(17),
            launch_version: "1.20.1".into(),
        },
    )?;
    let saved: Record = serde_json::from_reader(File::open(&file)?)?;
    assert_eq!(saved.loader, Loader::Vanilla);
    assert!(saved.build.is_none());
    assert_eq!(saved.launch_version.as_deref(), Some("1.20.1"));
    assert_eq!(saved.args, "-Dkeep=true");
    assert_eq!(fs::read(&save)?, b"world data");
    assert!(!directory.join("game/mods/example.jar").exists());
    assert_eq!(fs::read(&mod_file)?, b"mod data");

    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn metadata_lock_ends_at_scope_exit_even_with_an_inherited_descriptor() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("organization.lock");
    let guard = super::lock(&path)?;
    let duplicate = guard.0.try_clone()?;

    assert!(super::lock(&path).is_err());
    drop(guard);
    let _next = super::lock(&path)?;
    drop(duplicate);
    assert!(super::lock(&path).is_err());

    Ok(())
}

#[test]
fn scene_survives_rename_and_reload() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(CONFIG_FILE);
    for scene in ["island-1-4294967295-3", "sakura"] {
        let mut instance =
            Instance::new(1, "Original".into(), "1.21".into(), Loader::Vanilla, None);
        instance.home_scene = Some(scene.to_owned());
        instance.directory = Some(root.path().to_owned());
        write(&path, &Record::new(&instance))?;

        save_instance_name(&instance, "Renamed")?;
        let saved: Record = serde_json::from_reader(File::open(&path)?)?;
        let loaded = saved.into_instance(2)?;
        assert_eq!(loaded.name, "Renamed");
        assert_eq!(loaded.home_scene.as_deref(), Some(scene));
    }

    Ok(())
}
