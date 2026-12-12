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
    assert!(perform(root, Action::Save("River".into())).is_err());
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
