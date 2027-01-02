use super::*;
use sha1::{Digest as _, Sha1};

fn change(name: &str, enabled: bool, same_name: bool) -> ModReplacement {
    let before = ModRecord {
        project_id: name.into(),
        version_id: format!("{name}1"),
        name: name.into(),
        version: "1".into(),
        filename: format!("{name}.jar"),
    };
    let mut after = before.clone();
    after.version = "2".into();
    after.version_id = format!("{name}2");

    if !same_name {
        after.filename = format!("{name}-new.jar");
    }

    ModReplacement {
        before,
        after,
        enabled,
        original_sha1: hex::encode(Sha1::digest(b"old version")),
        sha1: hex::encode(Sha1::digest(b"new version")),
    }
}

#[test]
fn interrupted_batch_restores_original_names_and_disabled_suffix() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let directory = scratch.path();
    let changes = vec![change("Alpha", true, true), change("Beta", false, false)];
    let pending = pending_update(directory);
    let originals = pending.join(ORIGINALS);

    fs::create_dir_all(directory.join("game/mods"))?;
    fs::create_dir_all(&originals)?;
    write_manifest(
        directory,
        &changes
            .iter()
            .map(|change| change.before.clone())
            .collect::<Vec<_>>(),
    )?;
    super::super::super::write(&pending.join(JOURNAL), &changes)?;

    for change in &changes {
        fs::write(originals.join(&change.before.filename), b"old version")?;
    }

    let updated = active_path(directory, &changes[0].after, true)?;
    fs::write(updated, b"new version")?;
    let original_beta = active_path(directory, &changes[1].before, false)?;
    fs::write(&original_beta, b"old version")?;

    let installed = super::super::installed(directory)?;
    assert_eq!(installed.len(), 2);
    assert!(installed[0].enabled);
    assert!(!installed[1].enabled);
    assert_eq!(
        fs::read(directory.join("game/mods/Alpha.jar"))?,
        b"old version"
    );
    assert_eq!(fs::read(original_beta)?, b"old version");
    assert!(!pending.exists());

    Ok(())
}

#[test]
fn startup_preserves_unrecoverable_mod_transactions_until_the_original_returns() -> Result<()> {
    use crate::store::{CONFIG_FILE, load_library_from, write};

    let root = tempfile::tempdir()?;
    let dir = root.path().join("instances/instance-1");
    let pending = pending_update(&dir);
    let journal = pending.join(JOURNAL);
    let backup = pending.join(ORIGINALS).join("Alpha.jar");
    let original = dir.join("game/mods/Alpha.jar.disabled");
    let replacement = dir.join("game/mods/Alpha-new.jar.disabled");
    let update = change("Alpha", false, false);
    fs::create_dir_all(pending.join(ORIGINALS))?;
    fs::create_dir_all(dir.join("game/mods"))?;
    let config = serde_json::json!({"name":"Test","icon":"auto","version":"1.21.4"});
    write(&dir.join(CONFIG_FILE), &config)?;
    write_manifest(&dir, std::slice::from_ref(&update.before))?;
    write(&journal, &[update])?;
    fs::write(&replacement, b"new version")?;

    for contents in [None, Some(b"truncated")] {
        if let Some(bytes) = contents {
            fs::write(&backup, bytes)?;
        }
        let (library, failed) = load_library_from(root.path(), None)?;
        assert_eq!(failed, 1);
        assert!(library.instances.is_empty());
        assert!(journal.is_file());
        assert_eq!(fs::read(&replacement)?, b"new version");
        assert!(!original.exists());
    }

    fs::write(&backup, b"old version")?;
    let (library, failed) = load_library_from(root.path(), None)?;
    assert_eq!(failed, 0);
    assert_eq!(library.instances.len(), 1);
    assert!(!library.instances[0].mods[0].enabled);
    assert_eq!(fs::read(original)?, b"old version");
    assert!(!replacement.exists());
    assert!(!pending.exists());
    Ok(())
}

#[test]
fn unpublished_replacement_does_not_own_an_identical_local_file() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let pending = pending_update(dir);
    let update = change("Alpha", true, false);
    let mods = dir.join("game/mods");
    fs::create_dir_all(&mods)?;
    fs::create_dir_all(pending.join(ORIGINALS))?;
    write_manifest(dir, std::slice::from_ref(&update.before))?;
    crate::store::write(&pending.join(JOURNAL), &[update])?;
    fs::write(pending.join(ORIGINALS).join("Alpha.jar"), b"old version")?;
    fs::write(pending.join("Alpha-new.jar"), b"new version")?;
    fs::write(mods.join("Alpha-new.jar"), b"new version")?;

    recover_update(dir)?;
    assert_eq!(fs::read(mods.join("Alpha.jar"))?, b"old version");
    assert_eq!(fs::read(mods.join("Alpha-new.jar"))?, b"new version");
    assert!(!pending.exists());
    Ok(())
}

#[test]
fn disk_full_publishing_mod_manifest_allows_retry_and_rollback() -> Result<()> {
    check_mod_rollback(false)
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run scripts/core/test-restore-disk.sh"]
fn real_enospc_mod_rollback() -> Result<()> {
    check_mod_rollback(true)
}

fn check_mod_rollback(full_disk: bool) -> Result<()> {
    use crate::store::{faults::fail_write, restore};

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let mods = root.join("game/mods");
    let original = mods.join("Alpha.jar.disabled");
    let replacement = mods.join("Alpha-new.jar.disabled");
    let change = change("Alpha", false, false);
    let before = vec![change.before.clone()];
    let after = vec![change.after.clone()];
    let journal = Journal::Updates(vec![change]);
    fs::create_dir_all(&mods)?;
    fs::write(&original, b"old version")?;
    write_manifest(root, &before)?;
    let commit = || -> Result<()> {
        let stage = tempfile::tempdir_in(root)?;
        fs::write(stage.path().join("Alpha-new.jar"), b"new version")?;
        publish(root, &stage, &journal, before.clone(), &after)
    };

    if !full_disk {
        let error = fail_write(&root.join(super::super::MANIFEST), 8, commit).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::StorageFull
        );
        assert_eq!(read_manifest(root)?, before);
        assert_eq!(fs::read(&original)?, b"old version");
        assert!(!replacement.exists());
        assert!(!pending_update(root).exists());
        assert!(restore::list(root, root)?.is_empty());
    }
    commit()?;
    assert_eq!(read_manifest(root)?, after);
    assert_eq!(fs::read(&replacement)?, b"new version");
    let points = restore::list(root, root)?;
    assert_eq!(points.len(), 1);
    #[cfg(target_os = "linux")]
    if full_disk {
        restore::tests::check_full_disk(root, &points[0].id)?;
        assert_eq!(read_manifest(root)?, after);
        assert_eq!(fs::read(&replacement)?, b"new version");
        assert!(!original.exists());
    }
    restore::apply(root, root, &points[0].id, false)?;
    assert!(restore::list(root, root)?.is_empty());
    assert_eq!(read_manifest(root)?, before);
    assert_eq!(fs::read(original)?, b"old version");
    assert!(!replacement.exists());
    Ok(())
}

#[test]
fn recovery_cleans_the_backups_when_the_new_manifest_was_committed() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let directory = scratch.path();
    let changes = vec![change("Alpha", false, false)];
    let change = &changes[0];
    let pending = pending_update(directory);

    fs::create_dir_all(directory.join("game/mods"))?;
    fs::create_dir_all(pending.join(ORIGINALS))?;
    fs::write(
        pending.join(ORIGINALS).join(&change.before.filename),
        b"old version",
    )?;
    let target = active_path(directory, &change.after, false)?;
    fs::write(&target, b"new version")?;
    write_manifest(directory, std::slice::from_ref(&change.after))?;
    super::super::super::write(&pending.join(JOURNAL), &changes)?;

    let installed = super::super::installed(directory)?;
    assert_eq!(installed[0].record, change.after);
    assert!(!installed[0].enabled);
    assert_eq!(fs::read(target)?, b"new version");
    assert!(!pending.exists());

    Ok(())
}

#[test]
fn repair_commits_replacement_and_dependency_together_or_rolls_back() -> Result<()> {
    for collision in [true, false] {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let mods = root.join("game/mods");

        fs::create_dir_all(&mods)?;
        let replacement = change("first", true, false);
        let before = vec![replacement.before.clone()];
        write_manifest(root, &before)?;
        fs::write(mods.join("first.jar"), b"old version")?;
        let mut records = vec![replacement.after.clone()];
        let staged = tempfile::tempdir_in(root)?;
        fs::write(staged.path().join("first-new.jar"), b"new version")?;
        let mut additions = Vec::new();
        for name in ["second", "third"] {
            let item = change(name, true, true);
            fs::write(staged.path().join(&item.after.filename), b"new version")?;
            records.push(item.after.clone());
            additions.push(Addition {
                record: item.after,
                sha1: item.sha1,
            });
        }

        if collision {
            // Same bytes, but this file was not published by the transaction.
            fs::write(mods.join("third.jar"), b"new version")?;
        }

        let journal = Journal::Repair {
            replacements: vec![replacement],
            additions,
        };
        let result = publish(root, &staged, &journal, before.clone(), &records);
        assert!(!pending_update(root).exists());
        assert_eq!(fs::read(mods.join("third.jar"))?, b"new version");

        if collision {
            assert!(result.is_err());
            assert_eq!(fs::read(mods.join("first.jar"))?, b"old version");
            assert!(!mods.join("first-new.jar").exists());
            assert!(!mods.join("second.jar").exists());
            assert_eq!(read_manifest(root)?, before);
        } else {
            result?;
            assert!(!mods.join("first.jar").exists());
            assert_eq!(fs::read(mods.join("first-new.jar"))?, b"new version");
            assert_eq!(fs::read(mods.join("second.jar"))?, b"new version");
            assert_eq!(read_manifest(root)?, records);
        }
    }

    Ok(())
}

#[test]
fn interrupted_repair_preserves_changed_local_file() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let pending = pending_update(root);

    fs::create_dir_all(pending.join(ORIGINALS))?;
    fs::create_dir_all(root.join("game/mods"))?;
    let item = change("added", true, true);
    let journal = Journal::Repair {
        replacements: vec![],
        additions: vec![Addition {
            record: item.after,
            sha1: item.sha1,
        }],
    };
    super::super::super::write(&pending.join(JOURNAL), &journal)?;
    let path = root.join("game/mods/added.jar");
    fs::write(&path, b"local edit")?;
    assert!(recover_update(root).is_err());
    assert_eq!(fs::read(&path)?, b"local edit");
    assert!(pending.join(JOURNAL).is_file());

    Ok(())
}
