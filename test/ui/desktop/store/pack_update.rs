use super::*;

fn config(path: &Path, version: &str) -> Result<()> {
    write(
        &path.join(CONFIG_FILE),
        &serde_json::json!({
            "name": "Pack QA",
            "version": "1.21.4",
            "icon": "bamboo",
            "pack": {
                "project_id": "project1",
                "version_id": version,
                "title": "Pack",
                "version": version,
                "icon": null
            }
        }),
    )
}

#[test]
fn startup_skips_a_pack_with_an_unreadable_journal_until_retry() -> Result<()> {
    use crate::store::{faults::fail_read, load_library_from};

    let root = tempfile::tempdir()?;
    let instances = root.path().join("instances");
    let blocked = instances.join("instance-pending");
    let healthy = instances.join("instance-ready");
    for path in [&blocked, &healthy] {
        fs::create_dir_all(path.join("game"))?;
        config(path, "before")?;
    }
    interrupted(&blocked)?;
    let pending = blocked.join(PENDING);
    let journal = pending.join(TRANSACTION);
    let original = fs::read(&journal)?;
    let settings = blocked.join("game/config/conflict.toml");

    let (library, failed) = fail_read(&journal, 8, || load_library_from(root.path(), None))?;
    assert_eq!(failed, 1);
    assert_eq!(library.instances.len(), 1);
    assert_eq!(
        library.instances[0].directory.as_deref(),
        Some(healthy.as_path())
    );
    assert_eq!(fs::read(&journal)?, original);
    assert_eq!(fs::read(pending.join("original/0"))?, b"user edits");
    assert_eq!(fs::read(&settings)?, b"new settings");

    let (library, failed) = load_library_from(root.path(), None)?;
    assert_eq!(failed, 0);
    assert_eq!(library.instances.len(), 2);
    assert_eq!(fs::read(settings)?, b"user edits");
    assert_eq!(
        fs::read(blocked.join("game/saves/world/level.dat"))?,
        b"world"
    );
    assert!(!pending.exists());

    Ok(())
}

fn interrupted(directory: &Path) -> Result<()> {
    let game = directory.join("game");
    fs::create_dir_all(game.join("config"))?;
    fs::create_dir_all(game.join("saves/world"))?;
    let pending = directory.join(PENDING);
    fs::create_dir_all(pending.join("original"))?;
    let old = pending.join("original/0");
    let replaced = game.join("config/conflict.toml");
    let added = game.join("config/added.toml");

    fs::write(&old, "user edits")?;
    fs::write(&replaced, "new settings")?;
    fs::write(&added, "new default")?;
    fs::write(game.join("saves/world/level.dat"), "world")?;

    write(
        &pending.join(TRANSACTION),
        &Journal {
            project: "project1".into(),
            old_version: "before".into(),
            new_version: "after".into(),
            files: vec![
                FileUpdate {
                    path: "config/conflict.toml".into(),
                    before: Some(pack_file_hash(&old)?),
                    after: Some(pack_file_hash(&replaced)?),
                    keep_backup: true,
                },
                FileUpdate {
                    path: "config/added.toml".into(),
                    before: None,
                    after: Some(pack_file_hash(&added)?),
                    keep_backup: false,
                },
            ],
            mods_before: None,
        },
    )
}

#[test]
fn interrupted_pack_update_rolls_back_without_manipulating_saves() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "before")?;
    interrupted(path)?;
    recover_pack_update(path)?;
    assert_eq!(
        fs::read(path.join("game/config/conflict.toml"))?,
        b"user edits"
    );
    assert!(!path.join("game/config/added.toml").exists());
    assert_eq!(fs::read(path.join("game/saves/world/level.dat"))?, b"world");
    assert!(!pack_update_pending(path));

    Ok(())
}

#[test]
fn pack_rollback_preserves_local_files_when_publication_never_consumed_the_download() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    config(dir, "before")?;
    interrupted(dir)?;
    let incoming = dir.join(PENDING).join("incoming");
    let added = dir.join("game/config/added.toml");
    let replaced = dir.join("game/config/conflict.toml");
    fs::create_dir(&incoming)?;
    fs::copy(&replaced, incoming.join("0"))?;
    fs::copy(&added, incoming.join("1"))?;

    // Another writer filled both destinations before either download was published.
    assert!(recover_pack_update(dir).is_err());
    assert_eq!(fs::read(&added)?, b"new default");
    assert_eq!(fs::read(&replaced)?, b"new settings");
    assert_eq!(
        fs::read(dir.join(PENDING).join("original/0"))?,
        b"user edits"
    );

    fs::remove_file(&replaced)?;
    recover_pack_update(dir)?;
    assert_eq!(fs::read(added)?, b"new default");
    assert_eq!(fs::read(replaced)?, b"user edits");
    assert!(!pack_update_pending(dir));
    Ok(())
}

#[test]
fn committed_pack_update_keeps_backups_of_displaced_local_files() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "after")?;
    interrupted(path)?;
    recover_pack_update(path)?;
    assert_eq!(
        fs::read(path.join("game/config/conflict.toml"))?,
        b"new settings"
    );
    assert_eq!(
        fs::read(path.join(BACKUPS).join("after/config/conflict.toml"))?,
        b"user edits"
    );
    assert_eq!(
        fs::read(path.join("game/config/added.toml"))?,
        b"new default"
    );
    assert!(!pack_update_pending(path));

    Ok(())
}

#[cfg(unix)]
#[test]
fn revoked_access_does_not_hide_a_pending_update() -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "before")?;
    interrupted(path)?;

    let permissions = fs::metadata(path)?.permissions();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let probe = fs::symlink_metadata(path.join(PENDING));
    let pending = pack_update_pending(path);
    let recovery = recover_pack_update(path);
    fs::set_permissions(path, permissions)?;

    if let Err(error) = probe {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(pending);
        let error = recovery.unwrap_err();
        let cause = error.downcast_ref::<io::Error>().unwrap();
        assert_eq!(cause.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            fs::read(path.join(PENDING).join("original/0"))?,
            b"user edits"
        );
    }

    recover_pack_update(path)?;
    assert_eq!(
        fs::read(path.join("game/config/conflict.toml"))?,
        b"user edits"
    );
    assert!(!pack_update_pending(path));

    Ok(())
}

#[test]
fn retry_with_different_edits_keeps_both_conflict_backups() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "after")?;
    interrupted(path)?;
    let first = path.join(BACKUPS).join("after/config/conflict.toml");
    fs::create_dir_all(first.parent().unwrap())?;
    fs::write(&first, b"earlier edits")?;

    // Only one of the displaced paths already has a backup for this release.
    let pending = path.join(PENDING);
    let transaction = pending.join(TRANSACTION);
    let mut journal: Journal = serde_json::from_reader(File::open(&transaction)?)?;
    let second = pending.join("original/1");
    fs::write(&second, b"local settings")?;
    journal.files[1].before = Some(pack_file_hash(&second)?);
    journal.files[1].keep_backup = true;
    write(&transaction, &journal)?;

    // Simulate a restart after moving the backups but before detaching the journal.
    save_conflict_backups(path, &pending, &journal)?;
    assert!(!pending.join("original/0").exists());
    assert!(!second.exists());
    recover_pack_update(path)?;
    assert!(!pack_update_pending(path));
    assert_eq!(fs::read(first)?, b"earlier edits");
    assert_eq!(
        fs::read(path.join(BACKUPS).join("after/config/added.toml"))?,
        b"local settings"
    );
    assert_eq!(
        fs::read(path.join(BACKUPS).join("after-2/config/conflict.toml"))?,
        b"user edits"
    );
    assert!(!path.join(BACKUPS).join("after-3").exists());
    assert_eq!(
        fs::read(path.join("game/config/conflict.toml"))?,
        b"new settings"
    );

    Ok(())
}

#[test]
fn disk_full_while_restoring_mod_records_keeps_the_journal_for_restart() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "before")?;
    interrupted(path)?;
    let transaction = path.join(PENDING).join(TRANSACTION);
    let mut journal: Journal = serde_json::from_reader(File::open(&transaction)?)?;
    let old = vec![ModRecord::local("before.jar")];
    let new = vec![ModRecord::local("after.jar")];
    journal.mods_before = Some(old.clone());
    write(&transaction, &journal)?;
    mods::write_manifest(path, &new)?;

    let error = crate::store::faults::fail_write(&path.join(mods::MANIFEST), 8, || {
        recover_pack_update(path)
    })
    .unwrap_err();
    let cause = error.downcast_ref::<io::Error>().unwrap();
    assert_eq!(cause.kind(), io::ErrorKind::StorageFull);
    assert!(transaction.is_file());
    assert_eq!(mods::read_manifest(path)?, new);
    let live = path.join("game/config/conflict.toml");
    assert_eq!(fs::read(&live)?, b"user edits");

    recover_pack_update(path)?;
    assert_eq!(mods::read_manifest(path)?, old);
    assert_eq!(fs::read(live)?, b"user edits");
    assert!(!pack_update_pending(path));

    Ok(())
}

fn update_fixture(path: &Path) -> Result<(PackUpdatePlan, StagedPack)> {
    use serde_json::json;

    config(path, "before")?;
    let relative = "mods/pack.jar";
    let local = path.join("game").join(relative);
    let directory = tempfile::tempdir_in(path)?;
    let incoming = directory.path().join("game").join(relative);
    fs::create_dir_all(local.parent().unwrap())?;
    fs::create_dir_all(incoming.parent().unwrap())?;
    fs::write(&local, b"local mod")?;
    fs::write(&incoming, b"pack mod")?;
    let mut record = ModRecord::local("pack.jar");
    mods::write_manifest(path, std::slice::from_ref(&record))?;
    record.version = "updated".into();
    let after = pack_file_hash(&incoming)?;
    let current: Record = serde_json::from_reader(File::open(path.join(CONFIG_FILE))?)?;
    let mut pack = current.pack.unwrap().record;
    let plan = serde_json::from_value(json!({
        "current": pack,
        "target": {
            "id": "after", "project_id": pack.project_id, "version_number": "after",
            "date_published": "2026-01-01", "version_type": "release",
            "game_versions": ["1.21.4"], "loaders": [], "files": []
        },
        "game": "1.21.4",
        "review": {
            "automatic": [],
            "conflicts": [{
                "path": relative, "incoming": relative, "kind": "LocalAddition",
                "changes": [{
                    "path": relative, "incoming": relative,
                    "before": pack_file_hash(&local)?, "after": after
                }]
            }]
        },
        "old": {},
        "new": { (relative): { "hash": after } }
    }))?;
    pack.version_id = "after".into();
    pack.version = "after".into();
    let staged = StagedPack {
        directory,
        pack,
        icon: None,
        game: serde_json::from_value(json!({
            "id": "1.21.4", "type": "release", "releaseTime": "", "url": "", "sha1": ""
        }))?,
        loader: None,
        runtime: minecraft::InstalledVersion {
            required_java: Some(21),
            launch_version: "1.21.4".into(),
        },
        location: GameLocation::Isolated,
        mods: vec![record],
        shared_hashes: Default::default(),
    };

    Ok((plan, staged))
}

#[test]
fn keeping_all_local_conflicts_still_updates_and_restores_the_pack_version() -> Result<()> {
    use crate::store::restore;

    let instance = tempfile::tempdir()?;
    let path = instance.path();
    let (plan, mut staged) = update_fixture(path)?;
    let manifest = path.join(mods::MANIFEST);
    let before = fs::read(&manifest)?;
    let version = || -> Result<String> {
        let record: Record = serde_json::from_reader(File::open(path.join(CONFIG_FILE))?)?;
        Ok(record.pack.unwrap().record.version_id)
    };

    // The only file in this release conflicts with the local mod. Nothing was downloaded.
    fs::remove_file(staged.directory.path().join("game/mods/pack.jar"))?;
    staged.mods.clear();
    commit_pack_update(path, &plan, &staged, &BTreeSet::new())?;
    assert_eq!(version()?, "after");
    assert_eq!(fs::read(&manifest)?, before);
    assert!(!path.join(BACKUPS).exists());
    let points = restore::list(path, path)?;
    assert_eq!(points.len(), 1);
    restore::apply(path, path, &points[0].id, false)?;
    assert_eq!(version()?, "before");
    assert_eq!(fs::read(manifest)?, before);
    assert_eq!(fs::read(path.join("game/mods/pack.jar"))?, b"local mod");
    assert!(restore::list(path, path)?.is_empty());
    Ok(())
}

#[test]
fn disk_full_during_pack_publication_can_retry_and_roll_back() -> Result<()> {
    check_pack_rollback(false)
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run scripts/core/test-restore-disk.sh"]
fn real_enospc_pack_rollback() -> Result<()> {
    check_pack_rollback(true)
}

fn check_pack_rollback(full_disk: bool) -> Result<()> {
    use crate::store::{faults::fail_write, restore};

    let instance = tempfile::tempdir()?;
    let path = instance.path();
    let (plan, staged) = update_fixture(path)?;
    let choices = BTreeSet::from([0]);
    let config = path.join(CONFIG_FILE);
    let manifest = path.join(mods::MANIFEST);
    let original_config = fs::read(&config)?;
    let original_manifest = fs::read(&manifest)?;
    let live = path.join("game/mods/pack.jar");
    let backup = path.join(BACKUPS).join("after/mods/pack.jar");
    let save = path.join("game/saves/world/level.dat");
    fs::create_dir_all(save.parent().unwrap())?;
    fs::write(&save, b"world")?;
    let commit = || commit_pack_update(path, &plan, &staged, &choices);

    if !full_disk {
        for file in [&manifest, &config] {
            let error = fail_write(file, 8, commit).unwrap_err();
            let cause = error.downcast_ref::<io::Error>().unwrap();
            assert_eq!(cause.kind(), io::ErrorKind::StorageFull);
            assert!(!pack_update_pending(path));
            recover_pack_update(path)?;
            assert_eq!(fs::read(&live)?, b"local mod");
            assert_eq!(fs::read(&config)?, original_config);
            assert_eq!(fs::read(&manifest)?, original_manifest);
            assert_eq!(fs::read(&save)?, b"world");
            assert!(!backup.exists());
            assert!(restore::list(path, path)?.is_empty());
        }
    }
    commit()?;
    recover_pack_update(path)?;
    assert_eq!(fs::read(&live)?, b"pack mod");
    assert_eq!(mods::read_manifest(path)?, staged.mods);
    assert_eq!(fs::read(&backup)?, b"local mod");
    let points = restore::list(path, path)?;
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].operation, restore::Operation::Pack);

    #[cfg(target_os = "linux")]
    if full_disk {
        restore::tests::check_full_disk(path, &points[0].id)?;
        assert_eq!(fs::read(&live)?, b"pack mod");
        assert_eq!(fs::read(&save)?, b"world");
        assert_eq!(mods::read_manifest(path)?, staged.mods);
    }
    restore::apply(path, path, &points[0].id, false)?;
    assert_eq!(fs::read(&live)?, b"local mod");
    // Rollback treats absent optional settings and explicit nulls as equivalent.
    let before: Record = serde_json::from_slice(&original_config)?;
    let restored: Record = serde_json::from_reader(File::open(&config)?)?;
    assert_eq!(
        serde_json::to_value(restored)?,
        serde_json::to_value(before)?
    );
    assert_eq!(fs::read(&manifest)?, original_manifest);
    assert_eq!(fs::read(&backup)?, b"local mod");
    assert_eq!(fs::read(&save)?, b"world");
    assert!(restore::list(path, path)?.is_empty());

    Ok(())
}
