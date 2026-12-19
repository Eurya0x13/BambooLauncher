use super::*;
use std::path::PathBuf;
use zip::{ZipWriter, write::SimpleFileOptions};

fn input(root: &Path, name: &str, entry: &str) -> Result<PathBuf> {
    let path = root.join(name);
    let mut zip = ZipWriter::new(File::create(&path)?);
    zip.start_file(entry, SimpleFileOptions::default())?;
    zip.write_all(b"test")?;
    zip.finish()?;

    Ok(path)
}

fn read(paths: Vec<PathBuf>) -> Result<Vec<Item>> {
    let Selection::Items(items) = incoming::inspect(paths)? else {
        panic!()
    };

    Ok(items)
}

#[test]
fn review_keeps_disabled_mods_and_duplicate_worlds() -> Result<()> {
    let root = tempfile::tempdir()?;
    let p = root.path();
    fs::create_dir_all(p.join("game/mods"))?;
    fs::create_dir_all(p.join("game/saves/World"))?;
    fs::write(p.join("game/mods/existing.jar.disabled"), b"off")?;
    let review = plan(
        p,
        read(vec![
            input(p, "Existing.jar", "fabric.mod.json")?,
            input(p, "Mod.jar", "fabric.mod.json")?,
        ])?,
    )?;
    assert_eq!(review.skipped, ["mods/Existing.jar"]);
    assert_eq!(review.files[0].name, "Mod.jar");
    assert!(plan(p, read(vec![input(p, "a.zip", "World/level.dat")?])?)?.world_copy);

    Ok(())
}

#[test]
fn install_rechecks_conflicts_and_publishes_packs_to_their_own_folders() -> Result<()> {
    let root = tempfile::tempdir()?;
    let p = root.path();
    let paths = vec![
        input(p, "a.zip", "pack.mcmeta")?,
        input(p, "b.zip", "shaders/file.fsh")?,
    ];
    let planned = plan(p, read(paths.clone())?)?;

    fs::create_dir_all(p.join("game/shaderpacks"))?;
    let existing = p.join("game/shaderpacks/b.zip");
    fs::write(&existing, b"new")?;
    assert!(install(p, planned.files).is_err());
    assert_eq!(fs::read(&existing)?, b"new");
    assert!(!p.join("game/resourcepacks/a.zip").exists());
    fs::remove_file(&existing)?;
    let records = install(p, read(paths.clone())?)?;
    assert_eq!(records.len(), 2);
    assert_eq!(
        fs::read(p.join("game/resourcepacks/a.zip"))?,
        fs::read(&paths[0])?
    );
    assert_eq!(fs::read(existing)?, fs::read(&paths[1])?);
    assert_eq!(super::super::content::installed_content(p, &[])?.len(), 2);
    assert_eq!(plan(p, read(paths)?)?.skipped.len(), 2);

    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_destination_does_not_receive_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let p = root.path();
    fs::create_dir(p.join("game"))?;
    let external = tempfile::tempdir()?;
    std::os::unix::fs::symlink(external.path(), p.join("game/resourcepacks"))?;
    assert!(install(p, read(vec![input(p, "pack.zip", "pack.mcmeta")?])?).is_err());
    assert!(external.path().read_dir()?.next().is_none());

    Ok(())
}
