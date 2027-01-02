use super::*;
use crate::store::{faults, load_library_from};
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
fn interrupted_pack_rollback_restores_accessible_files_before_retry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let dir = &root.join("instances/instance-1");
    let pending = dir.join(PENDING);
    let game = dir.join("game");
    fs::create_dir_all(game.join("mods"))?;
    fs::create_dir_all(game.join("config"))?;
    let record = json!({"name":"Test","icon":"auto","version":"1.21.4"});
    write(&dir.join(CONFIG_FILE), &record)?;
    let jar = game.join("mods/example.jar");
    let cfg = game.join("config/pack.json");
    fs::write(&jar, b"old jar")?;
    fs::write(&cfg, b"old config")?;
    let files = [
        ("mods/example.jar".into(), sha(b"old jar"), sha(b"new jar")),
        (
            "config/pack.json".into(),
            sha(b"old config"),
            sha(b"new config"),
        ),
    ];
    capture(dir, Operation::Pack, files, None, None)?.complete();
    let id = list(dir, dir)?.pop().unwrap().id;

    // Both live files have been replaced but the point has not been consumed.
    fs::create_dir(&pending)?;
    let mut plan = Vec::new();
    for (i, (path, data)) in [(&jar, "new jar"), (&cfg, "new config")]
        .into_iter()
        .enumerate()
    {
        let backup = pending.join(format!("old-{i}"));
        fs::write(&backup, data)?;
        plan.push(Replacement {
            target: Target::Game(path.strip_prefix(&game)?.to_owned()),
            current: inspect(&backup)?,
            restored: inspect(path)?,
        });
    }
    let journal = pending.join("plan.json");
    write(&journal, &plan)?;
    let restart = || load_library_from(root, Some(root));
    let (library, failed) = faults::fail_read(&journal, 5, restart)?;
    assert_eq!(failed, 1);
    assert!(library.instances.is_empty());
    assert_eq!(fs::read(pending.join("old-0"))?, b"new jar");
    assert_eq!(fs::read(pending.join("old-1"))?, b"new config");

    // Losing access to the last entry must not strand an earlier mod in the journal.
    let hidden = game.join("offline");
    fs::rename(game.join("config"), &hidden)?;
    fs::write(game.join("config"), b"external file")?;
    let (library, failed) = restart()?;
    assert_eq!(failed, 1);
    assert!(library.instances.is_empty());
    assert_eq!(fs::read(&jar)?, b"new jar");
    assert_eq!(fs::read(game.join("config"))?, b"external file");
    assert_eq!(fs::read(pending.join("old-1"))?, b"new config");
    assert_eq!(list(dir, dir)?.pop().unwrap().id, id);

    fs::remove_file(game.join("config"))?;
    fs::rename(hidden, game.join("config"))?;
    let (library, failed) = restart()?;
    assert_eq!(failed, 0);
    assert_eq!(library.instances.len(), 1);
    assert!(!pending.exists());
    assert_eq!(fs::read(&cfg)?, b"new config");
    assert_eq!(fs::read(&jar)?, b"new jar");
    apply(dir, dir, &id, false)?;
    assert_eq!(fs::read(&cfg)?, b"old config");
    assert_eq!(fs::read(&jar)?, b"old jar");
    assert!(list(dir, dir)?.is_empty());

    Ok(())
}

#[test]
fn partial_rollback_writes_keep_the_point_and_allow_retry() -> Result<()> {
    for operation in [Operation::Mods, Operation::Pack] {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let game = dir.join("game");
        fs::create_dir_all(game.join("mods"))?;
        let jar = game.join("mods/example.jar");
        let old = ModRecord::local("example.jar");
        let mut new = old.clone();
        new.version = "2".into();
        let before = json!({"name":"Test","icon":"auto","version":"1.20.4"});
        let mut after = before.clone();
        after["version"] = json!("1.21.4");
        let pack = operation == Operation::Pack;

        fs::write(&jar, b"old jar")?;
        capture(
            dir,
            operation,
            [("mods/example.jar".into(), sha(b"old jar"), sha(b"new jar"))],
            Some((std::slice::from_ref(&old), std::slice::from_ref(&new))),
            pack.then_some((&before, &after)),
        )?
        .complete();
        fs::write(&jar, b"new jar")?;
        mods::write_manifest(dir, std::slice::from_ref(&new))?;
        let config = dir.join(CONFIG_FILE);
        write(&config, &after)?;
        let id = list(dir, dir)?.pop().unwrap().id;
        let backup = dir
            .join(ROOT)
            .join("objects")
            .join(snapshots::hash(b"old jar"));

        let targets = ["new-0", "new-1", "plan.json"]
            .into_iter()
            .chain(pack.then_some("new-2"));
        for target in targets {
            let result = faults::fail_write(Path::new(target), 3, || apply(dir, dir, &id, false));
            let error = result.err().unwrap();
            assert_eq!(
                error.downcast_ref::<std::io::Error>().unwrap().kind(),
                std::io::ErrorKind::StorageFull
            );
            assert_eq!(fs::read(&jar)?, b"new jar");
            assert_eq!(fs::read(&backup)?, b"old jar");
            assert_eq!(mods::read_manifest(dir)?, std::slice::from_ref(&new));
            assert_eq!(
                serde_json::from_reader::<_, Value>(File::open(&config)?)?,
                after
            );
            assert_eq!(list(dir, dir)?.pop().unwrap().id, id);
            assert!(!dir.join(PENDING).exists());
            for entry in fs::read_dir(dir)? {
                assert!(!entry?.file_name().to_string_lossy().starts_with(".revert-"));
            }
        }

        apply(dir, dir, &id, false)?;
        assert_eq!(fs::read(&jar)?, b"old jar");
        assert_eq!(mods::read_manifest(dir)?, vec![old]);
        let actual: Value = serde_json::from_reader(File::open(config)?)?;
        assert_eq!(actual, if pack { before } else { after });
        assert!(list(dir, dir)?.is_empty());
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

#[cfg(target_os = "linux")]
#[path = "../../../support/restore_disk.rs"]
mod disk;

#[cfg(target_os = "linux")]
pub(crate) fn check_full_disk(dir: &Path, id: &str) -> Result<()> {
    disk::interrupt(dir, || apply(dir, dir, id, false))?;
    assert_eq!(list(dir, dir)?.pop().unwrap().id, id);
    assert!(!dir.join(PENDING).exists());
    for entry in fs::read_dir(dir)? {
        assert!(!entry?.file_name().to_string_lossy().starts_with(".revert-"));
    }
    Ok(())
}
