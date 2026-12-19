use super::*;

#[test]
fn import_keeps_existing_world_and_finds_bundled_packs() -> Result<()> {
    let root = tempfile::tempdir()?;
    let instance = root.path();
    let existing = instance.join("game/saves/Map");

    fs::create_dir_all(&existing)?;
    fs::write(existing.join("level.dat"), b"existing")?;
    let staged = StagedWorld {
        directory: tempfile::tempdir_in(instance)?,
        name: "Map".into(),
    };
    let data = staged.world().join("datapacks");
    fs::create_dir_all(&data)?;
    fs::write(data.join("Bundled.zip"), b"pack")?;
    fs::write(staged.world().join("level.dat"), b"imported")?;

    let (imported, packs) = install_world(instance, staged, |_| Ok(()))?;
    assert_eq!(imported.folder, "Map (2)");
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].world.as_deref(), Some("Map (2)"));
    assert_eq!(fs::read(existing.join("level.dat"))?, b"existing");
    rename_world(instance, &imported.folder, "新地图")?;
    let worlds = installed_worlds(instance)?;
    assert!(
        worlds
            .iter()
            .any(|world| world.folder == "Map (2)" && world.name == "新地图")
    );
    assert_eq!(super::super::installed_content(instance, &worlds)?, packs);

    Ok(())
}
