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
        original_sha1: format!("{:x}", Sha1::digest(b"old version")),
        sha1: format!("{:x}", Sha1::digest(b"new version")),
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
