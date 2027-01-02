use super::*;
use flate2::{Compression, write::GzEncoder};

fn world(content: &Path, name: &str) -> Result<PathBuf> {
    let world = content.join("game/saves").join(name);
    fs::create_dir_all(world.join("region"))?;
    let mut level = GzEncoder::new(File::create(world.join(LEVEL_FILE))?, Compression::fast());
    level.write_all(&[10, 0, 0, 0])?;
    level.finish()?;
    fs::write(world.join("session.lock"), "lock")?;
    fs::write(world.join("region/r.0.mca"), "original")?;

    Ok(world)
}

#[test]
fn changed_files_are_incremental_and_manual_copies_survive_retention() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = world(root, "Forest")?;

    assert_eq!(automatic(root)?, 0);
    assert!(!root.join("world-backups").exists());
    let (list, _) = perform(root, Action::Save("Forest".into()))?;
    assert_eq!(list.backups[0].files, 2);
    let manual = list.backups[0].id.clone();
    perform(root, Action::SetAutomatic(3))?;
    assert_eq!(automatic(root)?, 0);

    for n in 0..4 {
        fs::write(source.join("region/r.0.mca"), n.to_string())?;
        assert_eq!(automatic(root)?, 1);
        assert_eq!(automatic(root)?, 0);
    }

    assert_eq!(fs::read_dir(root.join("world-backups/objects"))?.count(), 5);
    let (list, restored) = perform(
        root,
        Action::Restore {
            id: manual.clone(),
            replace: false,
        },
    )?;
    assert_eq!(list.backups.len(), 4);
    assert_eq!(restored.as_deref(), Some("Forest (2)"));
    assert_eq!(
        fs::read_to_string(root.join("game/saves/Forest (2)/region/r.0.mca"))?,
        "original"
    );
    assert_eq!(fs::read_to_string(source.join("region/r.0.mca"))?, "3");
    let zip = export(root, &manual, root)?;
    let mut zip = zip::ZipArchive::new(File::open(zip)?)?;
    assert_eq!(zip.len(), 2);
    assert!(zip.by_name("session.lock").is_err());
    assert_eq!(zip.by_name("region/r.0.mca")?.size(), 8);
    let (list, _) = perform(
        root,
        Action::Restore {
            id: manual.clone(),
            replace: true,
        },
    )?;
    assert_eq!(list.backups[0].kind, Kind::BeforeOverwrite);
    assert_eq!(
        fs::read_to_string(source.join("region/r.0.mca"))?,
        "original"
    );
    perform(root, Action::Delete(manual))?;
    assert_eq!(fs::read_dir(root.join("world-backups/objects"))?.count(), 4);

    Ok(())
}

#[test]
fn locking_and_corruption_never_replace_a_world() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = world(root, "River")?;
    let lock = File::open(source.join("session.lock"))?;

    lock.try_lock()?;
    let error = perform(root, Action::Save("River".into()))
        .err()
        .expect("locked world");
    assert_eq!(format!("{error:#}"), tr!("存档正在使用，请退出世界"));
    drop(lock);
    let (list, _) = perform(root, Action::Save("River".into()))?;
    let id = list.backups[0].id.clone();
    fs::write(source.join("region/r.0.mca"), "still here")?;
    fs::write(
        root.join("world-backups/objects")
            .join(snapshots::hash(b"original")),
        b"tampered",
    )?;
    assert!(
        perform(
            root,
            Action::Restore {
                id: id.clone(),
                replace: true
            }
        )
        .is_err()
    );
    assert!(export(root, &id, root).is_err());
    assert_eq!(
        fs::read_to_string(source.join("region/r.0.mca"))?,
        "still here"
    );
    fs::write(
        root.join("world-backups/records")
            .join(format!("{id}.json")),
        b"{}",
    )?;
    assert!(perform(root, Action::List).is_err());
    assert!(source.join(LEVEL_FILE).exists());

    Ok(())
}

#[test]
fn restoration_survives_removal_of_the_source() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = world(root, "River")?;
    let (list, _) = perform(root, Action::Save("River".into()))?;
    let id = list.backups[0].id.clone();

    fs::rename(&source, root.join("elsewhere"))?;
    let (_, restored) = perform(root, Action::Restore { id, replace: false })?;
    assert_eq!(restored.as_deref(), Some("River"));
    assert!(source.join(LEVEL_FILE).exists());
    assert!(!source.join("session.lock").exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_redirected_paths_and_ambiguous_folders() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let source = world(root, "River")?;

    std::os::unix::fs::symlink(root, source.join("other"))?;

    for name in ["River", "../River", "..", "/", ""] {
        assert!(perform(root, Action::Save(name.into())).is_err());
    }

    assert!(perform(root, Action::List)?.0.backups.is_empty());

    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
#[test]
fn exchange_keeps_world_visible_without_staging_cleanup() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    for relative in ["instances/instance-1", "shared-game"] {
        let root = tmp.path().join(relative);
        let original = world(&root, "Lake")?;
        let staged = root.join("game/.restore-test/new");
        let region = original.join("region/r.0.mca");

        assert_eq!(
            exchange_world(&original, &staged).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(fs::read_to_string(&region)?, "original");
        fs::create_dir_all(staged.join("region"))?;
        fs::copy(original.join(LEVEL_FILE), staged.join(LEVEL_FILE))?;
        fs::write(staged.join("region/r.0.mca"), "restored")?;
        assert!(exchange_world(&original, &staged)?);

        // A killed process leaves the previous directory behind.
        assert_eq!(fs::read_to_string(&region)?, "restored");
        assert_eq!(
            fs::read_to_string(staged.join("region/r.0.mca"))?,
            "original"
        );
        perform(&root, Action::SetAutomatic(3))?;
        assert_eq!(automatic(&root)?, 1);
    }

    Ok(())
}

#[test]
fn interrupted_restore_preserves_world_and_backup_for_retry() -> Result<()> {
    for location in ["instances/instance-1", "shared-game"] {
        for replace in [false, true] {
            let temp = tempfile::tempdir()?;
            let root = temp.path().join(location);
            let source = world(&root, "Lake")?;
            let region = Path::new("region/r.0.mca");
            let (list, _) = perform(&root, Action::Save("Lake".into()))?;
            let id = &list.backups[0].id;
            let record = root
                .join("world-backups/records")
                .join(format!("{id}.json"));
            let saved = fs::read(&record)?;
            fs::write(source.join(region), b"local edits")?;
            let restore = || {
                perform(
                    &root,
                    Action::Restore {
                        id: id.clone(),
                        replace,
                    },
                )
            };

            for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::StorageFull] {
                let result = match kind {
                    io::ErrorKind::PermissionDenied => faults::fail_read(&record, 8, restore),
                    _ => faults::fail_write(region, 4, restore),
                };
                let error = result.err().expect("restore must surface the I/O error");
                assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), kind);
                assert_eq!(fs::read(source.join(region))?, b"local edits");
                assert_eq!(fs::read(&record)?, saved);
                assert_eq!(perform(&root, Action::List)?.0.backups.len(), 1);
                assert_eq!(fs::read_dir(root.join("game/saves"))?.count(), 1);
                assert_eq!(fs::read_dir(root.join("game"))?.count(), 1);
            }

            let (list, name) = restore()?;
            let target = root.join("game/saves").join(name.unwrap());
            assert_eq!(fs::read(target.join(region))?, b"original");
            if replace {
                assert_eq!(target, source);
                let undo = list
                    .backups
                    .iter()
                    .find(|b| b.kind == Kind::BeforeOverwrite)
                    .unwrap();
                perform(
                    &root,
                    Action::Restore {
                        id: undo.id.clone(),
                        replace: true,
                    },
                )?;
            } else {
                assert_ne!(target, source);
            }
            assert_eq!(fs::read(source.join(region))?, b"local edits");
        }
    }

    Ok(())
}

#[test]
fn insufficient_staging_space_preserves_shared_and_isolated_worlds() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    for relative in ["instances/instance-1", "shared-game"] {
        let root = tmp.path().join(relative);
        let source = world(&root, "Lake")?;
        perform(&root, Action::SetAutomatic(3))?;
        assert_eq!(automatic(&root)?, 1);
        let region = source.join("region/r.0.mca");
        fs::write(&region, "local edits")?;
        let mut store = Store::open(&root)?;
        let id = store.records[0].0.clone();

        // Exercise the real space check without allocating or filling the disk.
        let file = "region/r.0.mca";
        let original_size = store.records[0].1.files[file].size;

        store.records[0].1.files.get_mut(file).unwrap().size = u64::MAX;

        for replace in [false, true] {
            let error = store.restore(&id, replace).unwrap_err();
            assert_eq!(error.to_string(), tr!("目标存储空间不足。"));
            assert_eq!(fs::read_to_string(&region)?, "local edits");
            assert_eq!(store.records.len(), 1);
            assert_eq!(fs::read_dir(&store.saves)?.count(), 1);
        }

        store.records[0].1.files.get_mut(file).unwrap().size = original_size;
        store.restore(&id, true)?;
        assert_eq!(fs::read_to_string(&region)?, "original");
        let before = store
            .catalog()
            .backups
            .into_iter()
            .find(|record| record.kind == Kind::BeforeOverwrite)
            .unwrap();
        perform(
            &root,
            Action::Restore {
                id: before.id,
                replace: true,
            },
        )?;
        assert_eq!(fs::read_to_string(&region)?, "local edits");
    }

    Ok(())
}

#[cfg(target_os = "linux")]
#[path = "../../support/restore_disk.rs"]
mod disk;

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run scripts/core/test-restore-disk.sh"]
fn real_enospc_world_restore() -> Result<()> {
    for replace in [false, true] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let source = world(root, "Lake")?;
        let region = source.join("region/r.0.mca");
        let (list, _) = perform(root, Action::Save("Lake".into()))?;
        let id = list.backups[0].id.clone();
        fs::write(&region, b"later edits")?;
        let restore = || {
            perform(
                root,
                Action::Restore {
                    id: id.clone(),
                    replace,
                },
            )
        };
        disk::interrupt(root, restore)?;
        assert_eq!(fs::read(&region)?, b"later edits");
        assert_eq!(perform(root, Action::List)?.0.backups[0].id, id);
        assert_eq!(fs::read_dir(root.join("game"))?.count(), 1);
        let (list, name) = restore()?;
        let dest = root.join("game/saves").join(name.unwrap());
        assert_eq!(dest == source, replace);
        assert_eq!(fs::read(dest.join("region/r.0.mca"))?, b"original");
        if replace {
            let undo = list
                .backups
                .iter()
                .find(|b| b.kind == Kind::BeforeOverwrite)
                .unwrap();
            perform(
                root,
                Action::Restore {
                    id: undo.id.clone(),
                    replace: true,
                },
            )?;
        }
        assert_eq!(fs::read(&region)?, b"later edits");
    }
    Ok(())
}
