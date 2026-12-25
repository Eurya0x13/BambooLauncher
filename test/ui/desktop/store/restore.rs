use super::*;
use serde_json::json;
use sha1::{Digest as _, Sha1};

fn sha(bytes: &[u8]) -> Option<String> {
    Some(hex::encode(Sha1::digest(bytes)))
}

#[test]
fn omitted_optional_settings_do_not_create_changes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let empty = json!({});
    let nulls = json!({"kind":null,
    "build":null,
    "required_java":null,
    "launch_version":null,
    "pack":null});

    capture(dir, Operation::Loader, [], None, Some((&empty, &nulls)))?.complete();
    assert!(list(dir, dir)?.is_empty());
    assert_ne!(setting_value("version", Some(&Value::Null)), None);
    assert_ne!(setting_value("loader", Some(&Value::Null)), None);

    Ok(())
}

#[test]
fn loader_rollback_accepts_null_build_but_not_a_later_change() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::create_dir(dir.join("game"))?;
    let before = json!({"name":"Test","icon":"auto","version":"1.20.1",
        "loader":"Fabric","build":"0.20.1","launch_version":"fabric-loader-0.20.1-1.20.1"});
    let mut vanilla = before.clone();
    vanilla["loader"] = json!("Vanilla");
    vanilla["build"] = Value::Null;
    vanilla["launch_version"] = json!("1.20.1");
    capture(dir, Operation::Loader, [], None, Some((&before, &vanilla)))?.complete();
    let id = list(dir, dir)?.pop().unwrap().id;
    let config = dir.join(CONFIG_FILE);
    let mut modified = vanilla.clone();

    modified["build"] = json!("different");
    write(&config, &modified)?;
    assert!(apply(dir, dir, &id, false).is_err());
    assert_eq!(
        serde_json::from_reader::<_, Value>(File::open(&config)?)?,
        modified
    );
    write(&config, &vanilla)?;
    apply(dir, dir, &id, false)?;
    assert_eq!(
        serde_json::from_reader::<_, Value>(File::open(&config)?)?,
        before
    );
    assert!(list(dir, dir)?.is_empty());

    Ok(())
}

#[test]
fn pack_rollback_preserves_saves_later_additions_and_custom_settings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let game = dir.join("game");

    for name in ["config", "mods", "saves/My world"] {
        fs::create_dir_all(game.join(name))?;
    }

    let before =
        json!({"name":"Initial","icon":"bamboo","version":"1.20.4","loader":"Fabric","build":"1"});
    let mut after = before.clone();
    after["version"] = json!("1.21.4");
    after["build"] = json!("2");
    let cfg = game.join("config/pack.json");
    fs::write(&cfg, b"old")?;
    let old = ModRecord::local("old.jar");
    let new = ModRecord::local("new.jar");
    let extra = ModRecord::local("custom.jar");

    fs::write(game.join("mods/old.jar.disabled"), b"old jar")?;
    let paths = [
        ("config/pack.json".into(), sha(b"old"), sha(b"new")),
        ("mods/old.jar.disabled".into(), sha(b"old jar"), None),
        ("mods/new.jar.disabled".into(), None, sha(b"new jar")),
    ];
    let point = capture(
        dir,
        Operation::Pack,
        paths,
        Some((&[old.clone()], &[new.clone()])),
        Some((&before, &after)),
    )?;
    fs::write(&cfg, b"new")?;
    fs::remove_file(game.join("mods/old.jar.disabled"))?;
    fs::write(game.join("mods/new.jar.disabled"), b"new jar")?;
    after["name"] = json!("My new name");
    write(&dir.join(CONFIG_FILE), &after)?;
    point.complete();
    mods::write_manifest(dir, &[new, extra.clone()])?;
    fs::write(game.join("mods/custom.jar"), b"added")?;
    fs::write(game.join("saves/My world/level.dat"), b"new progress")?;
    let points = list(dir, dir)?;
    assert_eq!(points.len(), 1);
    let id = &points[0].id;
    fs::write(&cfg, b"user change")?;
    assert!(apply(dir, dir, id, false).is_err());
    assert_eq!(fs::read(&cfg)?, b"user change");
    assert!(game.join("mods/new.jar.disabled").exists());
    fs::write(&cfg, b"new")?;
    let restored = apply(dir, dir, id, false)?.unwrap();
    assert_eq!(restored.name, "My new name");
    assert_eq!(restored.version, "1.20.4");
    assert_eq!(restored.build.as_deref(), Some("1"));
    assert_eq!(fs::read(&cfg)?, b"old");
    assert_eq!(fs::read(game.join("mods/old.jar.disabled"))?, b"old jar");
    assert!(!game.join("mods/new.jar.disabled").exists());
    assert_eq!(fs::read(game.join("mods/custom.jar"))?, b"added");
    assert_eq!(
        fs::read(game.join("saves/My world/level.dat"))?,
        b"new progress"
    );
    assert_eq!(mods::read_manifest(dir)?, vec![extra, old]);
    assert!(list(dir, dir)?.is_empty());

    Ok(())
}

#[test]
fn interrupted_rollback_recovers_or_preserves_conflicts() -> Result<()> {
    for edited in [false, true] {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let pending = dir.join(PENDING);

        fs::create_dir(&pending)?;
        fs::create_dir(dir.join("game"))?;
        let file = dir.join("game/options.txt");
        let prior = pending.join("old-0");
        fs::write(&prior, b"updated")?;
        fs::write(&file, b"restored")?;
        write(
            &pending.join("plan.json"),
            &[Replacement {
                target: Target::Game("options.txt".into()),
                current: inspect(&prior)?,
                restored: inspect(&file)?,
            }],
        )?;

        if edited {
            fs::write(&file, b"external edit")?;
            assert!(recover(dir).is_err());
            assert_eq!(fs::read(&file)?, b"external edit");
            assert_eq!(fs::read(prior)?, b"updated");
        } else {
            recover(dir)?;
            assert_eq!(fs::read(&file)?, b"updated");
            assert!(!pending.exists());
        }
    }

    Ok(())
}

#[test]
fn no_snapshot_for_failure_and_no_game_data_outside_the_allowed_tree() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::create_dir(dir.join("game"))?;

    for invalid in [
        "saves/world/level.dat",
        "../instance.json",
        "logs/latest.log",
    ] {
        assert!(
            capture(
                dir,
                Operation::Pack,
                [(invalid.into(), None, sha(b"data"))],
                None,
                None
            )
            .is_err()
        );
    }

    drop(capture(
        dir,
        Operation::Loader,
        [],
        None,
        Some((&json!({"build":"1"}), &json!({"build":"2"}))),
    )?);
    assert!(list(dir, dir)?.is_empty());

    Ok(())
}

#[test]
fn low_space_does_not_consume_the_point_or_change_shared_and_isolated_files() -> Result<()> {
    for shared in [false, true] {
        let tmp = tempfile::tempdir()?;
        let instance = tmp.path().join("instances/instance-1");
        fs::create_dir_all(&instance)?;

        let content = if shared {
            tmp.path().join("shared-game")
        } else {
            instance.clone()
        };

        let game = content.join("game");
        fs::create_dir_all(game.join("mods"))?;
        let file = game.join("mods/test.jar");
        fs::write(&file, b"before")?;
        let plan = [("mods/test.jar".into(), sha(b"before"), sha(b"after"))];
        capture(&content, Operation::Mods, plan, None, None)?.complete();
        fs::write(&file, b"after")?;
        let point = list(&instance, &content)?.pop().unwrap();
        assert_eq!(point.directory, content);
        let root = content.join(ROOT);
        let mut oversized = read(&root, &point.id)?;
        oversized.files[0].original.as_mut().unwrap().size = u64::MAX;
        let json = serde_json::to_vec(&oversized)?;
        let key = snapshots::hash(&json);
        let extra = root.join(format!("{key}.json"));

        fs::write(&extra, json)?;
        let err = apply(&content, &content, &key, false).err().unwrap();
        assert_eq!(err.to_string(), tr!("目标存储空间不足。"));
        assert_eq!(fs::read(&file)?, b"after");
        assert!(!content.join(PENDING).exists());
        assert_eq!(list(&instance, &content)?.len(), 2);
        fs::remove_file(extra)?;
        apply(&content, &content, &point.id, false)?;
        assert_eq!(fs::read(&file)?, b"before");
        assert!(list(&instance, &content)?.is_empty());
    }

    Ok(())
}

#[test]
fn cleanup_preserves_shared_objects_until_the_final_reference_is_removed() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let game = dir.join("game");
    fs::create_dir_all(game.join("config"))?;

    for path in ["config/a.json", "config/b.json"] {
        fs::write(game.join(path), b"shared")?;
        let changes = [(path.into(), sha(b"shared"), None)];
        capture(dir, Operation::Pack, changes, None, None)?.complete();
    }

    let points = list(dir, dir)?;
    assert_eq!(points.len(), 2);
    let objects = dir.join(ROOT).join("objects");
    assert_eq!(fs::read_dir(&objects)?.count(), 1);
    assert_eq!(unused(dir, None)?.count(), 0);

    apply(dir, dir, &points[0].id, true)?;
    assert_eq!(fs::read_dir(&objects)?.count(), 1);
    assert_eq!(unused(dir, None)?.count(), 0);

    apply(dir, dir, &points[1].id, true)?;
    assert_eq!(fs::read_dir(&objects)?.count(), 0);

    Ok(())
}
