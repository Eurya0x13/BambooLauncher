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

    let target = RemovalTarget::new(&instance)?;
    let preparing = minecraft::game_directory::lock(&directory)?;
    assert!(target.remove().is_err());
    drop(preparing);
    let running = lock(&directory.join(minecraft::settings::GAME_USE_LOCK))?;
    assert!(target.remove().is_err());
    assert_eq!(fs::read(&save)?, b"keep this save");
    drop(running);

    target.remove()?;
    assert!(!directory.exists());

    Ok(())
}

#[test]
fn removal_target_checks_both_paths_and_keeps_shared_content() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("instance");
    let shared = root.path().join("shared");
    fs::create_dir_all(&directory)?;
    fs::create_dir_all(&shared)?;
    fs::write(shared.join("world"), b"keep")?;

    let mut instance = Instance::new(1, "Shared".into(), "1.21".into(), Loader::Vanilla, None);
    instance.directory = Some(directory.clone());
    instance.shared_directory = Some(shared.clone());
    let target = RemovalTarget::new(&instance)?;
    assert!(target.matches(&instance));

    instance.shared_directory = None;
    assert!(!target.matches(&instance));
    instance.shared_directory = Some(shared.clone());
    instance.directory = Some(root.path().join("another"));
    assert!(!target.matches(&instance));

    let active = minecraft::game_directory::lock(&shared)?;
    assert!(target.remove().is_err());
    drop(active);
    target.remove()?;
    assert!(!directory.exists());
    assert_eq!(fs::read(shared.join("world"))?, b"keep");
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

#[test]
fn queued_settings_keep_the_original_directory_and_unrelated_fields() -> Result<()> {
    let root = tempfile::tempdir()?;
    let first = root.path().join("first");
    let second = root.path().join("second");
    fs::create_dir(&first)?;
    fs::create_dir(&second)?;

    let mut instance = Instance::new(1, "Original".into(), "1.21".into(), Loader::Vanilla, None);
    instance.directory = Some(first.clone());
    let mut config = serde_json::to_value(Record::new(&instance))?;
    config["extra"] = serde_json::json!({ "keep": true });
    write(&first.join(CONFIG_FILE), &config)?;
    write(&second.join(CONFIG_FILE), &config)?;

    let edit = SettingsTarget::new(&instance)?;
    instance.directory = Some(second.clone());
    assert!(edit != SettingsTarget::new(&instance)?);
    edit.save("First", &InstanceOptions::default(), &InstanceIcon::Bamboo)?;

    let read = |directory: &Path| -> Result<serde_json::Value> {
        Ok(serde_json::from_reader(File::open(
            directory.join(CONFIG_FILE),
        )?)?)
    };
    assert_eq!(read(&second)?, config);
    config["name"] = "First".into();
    config["icon"] = "bamboo".into();
    config["options"] = serde_json::to_value(InstanceOptions::default())?;
    assert_eq!(read(&first)?, config);

    config["launch_version"] = "changed-since-submission".into();
    write(&first.join(CONFIG_FILE), &config)?;
    assert!(edit.rename("Stale name").is_err());
    assert!(
        edit.save("Stale", &InstanceOptions::default(), &InstanceIcon::Auto)
            .is_err()
    );
    assert_eq!(read(&first)?, config);
    Ok(())
}

#[test]
fn refresh_keeps_true_mod_and_save_counts_and_reuses_ids_after_read_errors() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mods = root.path().join("game/mods");
    let saves = root.path().join("game/saves");
    fs::create_dir_all(&mods)?;
    fs::create_dir_all(&saves)?;

    let mut library = Library::default();
    let mut item = Instance::new(
        library.allocate_id(),
        "Library".into(),
        "1.21".into(),
        Loader::Fabric,
        None,
    );
    item.directory = Some(root.path().to_owned());

    for i in 0..101 {
        fs::write(mods.join(format!("{i:03}.jar")), b"mod")?;
        let world = saves.join(format!("{i:03}"));
        fs::create_dir(&world)?;
        fs::write(world.join("level.dat"), b"world")?;
    }
    fs::create_dir(saves.join("unfinished"))?;
    fs::write(mods.join("100.jar.disabled"), b"disabled twin")?;
    fs::write(mods.join("extra.litemod.disabled"), b"local")?;
    fs::write(mods.join("ignore.txt"), b"metadata")?;
    fs::create_dir(mods.join("not-a-file.jar"))?;
    let mut managed = ModRecord::local("100.jar");
    managed.name = "Managed".into();
    mods::write_manifest(
        root.path(),
        &[managed.clone(), ModRecord::local("missing.jar")],
    )?;

    assert_eq!(load_instance_contents(&mut item, &mut library), 0);
    assert_eq!(item.mods.len(), 102);
    assert_eq!(item.worlds.len(), 101);
    assert_eq!(item.mods[0].record, managed);
    assert!(item.mods[0].enabled);
    assert!(!item.mods.last().unwrap().enabled);
    let managed_id = item.mods[0].id;
    let save_id = item.worlds[100].id;

    fs::remove_file(mods.join("100.jar"))?;
    fs::remove_file(saves.join("000/level.dat"))?;
    fs::write(root.path().join("mods.json"), b"invalid")?;
    fs::write(root.path().join("world-names.json"), b"invalid")?;
    assert_eq!(load_instance_contents(&mut item, &mut library), 2);
    assert_eq!(item.mods.len(), 102);
    assert_eq!(item.worlds.len(), 101);

    mods::write_manifest(root.path(), &[managed])?;
    fs::remove_file(root.path().join("world-names.json"))?;
    fs::remove_file(mods.join("000.jar"))?;
    assert_eq!(load_instance_contents(&mut item, &mut library), 0);
    assert_eq!(item.mods.len(), 101);
    assert_eq!(item.worlds.len(), 100);
    assert!(!item.mods[0].enabled);
    assert_eq!(item.mods[0].id, managed_id);
    assert_eq!(item.worlds[99].id, save_id);

    Ok(())
}

#[test]
fn refresh_reuses_first_mod_id_after_duplicate_manifest_entries() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mods = root.path().join("game/mods");
    fs::create_dir_all(&mods)?;
    fs::write(mods.join("demo.jar"), b"mod")?;
    let record = ModRecord::local("demo.jar");
    mods::write_manifest(root.path(), &[record.clone(), record.clone()])?;

    let mut library = Library::default();
    let mut item = Instance::new(
        library.allocate_id(),
        "Library".into(),
        "1.21".into(),
        Loader::Fabric,
        None,
    );
    item.directory = Some(root.path().to_owned());
    assert_eq!(load_instance_contents(&mut item, &mut library), 0);
    let first = item.mods[0].id;

    mods::write_manifest(root.path(), &[record])?;
    assert_eq!(load_instance_contents(&mut item, &mut library), 0);
    assert_eq!(item.mods.len(), 1);
    assert_eq!(item.mods[0].id, first);

    Ok(())
}

#[cfg(unix)]
#[test]
fn save_scan_rechecks_each_world_and_rejects_linked_data_packs() -> Result<()> {
    let root = tempfile::tempdir()?;
    let folder = root.path().join("game/saves/World");
    let packs = folder.join("datapacks");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("level.dat"), b"world")?;

    let worlds = installed_worlds(root.path())?;
    assert_eq!(worlds.len(), 1);
    assert!(installed_content(root.path(), &worlds)?.is_empty());

    std::os::unix::fs::symlink(root.path(), &packs)?;
    assert!(installed_content(root.path(), &worlds).is_err());
    fs::remove_file(packs)?;
    fs::remove_file(folder.join("level.dat"))?;
    assert!(installed_content(root.path(), &worlds).is_err());

    Ok(())
}

#[test]
fn shared_recovery_failure_keeps_isolated_instances_visible() -> Result<()> {
    let root = tempfile::tempdir()?;
    let private = root.path();
    let shared = private.join("shared-game");
    fs::create_dir_all(&shared)?;
    fs::write(shared.join(".rollback-pending"), b"invalid")?;

    for (name, location) in [
        ("isolated", GameLocation::Isolated),
        ("shared", GameLocation::Shared),
    ] {
        let directory = private.join("instances").join(format!("instance-{name}"));
        fs::create_dir_all(directory.join("game"))?;
        let mut record: Record =
            serde_json::from_str(r#"{"name":"Instance","version":"1.21.4","icon":"auto"}"#)?;
        record.game_location = location;
        write(&directory.join(CONFIG_FILE), &record)?;
    }

    let (library, failed) = load_library_from(private, Some(private))?;
    assert_eq!(failed, 1);
    assert_eq!(library.instances.len(), 1);
    assert_eq!(
        library.instances[0].directory.as_ref().unwrap(),
        &private.join("instances/instance-isolated")
    );
    Ok(())
}
