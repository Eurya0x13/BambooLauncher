use super::*;
#[test]
fn moves_complete_tree_only_when_idle_and_never_replaces_an_instance() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("a/instances/instance-one");
    let target = temp.path().join("b");
    fs::create_dir_all(source.join("game/saves/World"))?;
    fs::write(source.join("instance.json"), "{}")?;
    fs::write(source.join("game/saves/World/level.dat"), "world")?;
    let lock = game_directory::lock(&source)?;
    assert!(relocate(&source, &target).is_err());
    drop(lock);
    let link = source.join("symlink");
    std::os::unix::fs::symlink(temp.path(), &link)?;
    assert!(relocate(&source, &target).is_err());
    fs::remove_file(link)?;
    let dest = relocate(&source, &target)?;
    assert!(!source.exists());
    assert_eq!(fs::read(dest.join("game/saves/World/level.dat"))?, b"world");
    fs::create_dir(&source)?;
    fs::write(source.join("instance.json"), "other")?;
    assert!(relocate(&source, &target).is_err());
    assert_eq!(fs::read(source.join("instance.json"))?, b"other");
    assert_eq!(fs::read(dest.join("instance.json"))?, b"{}");
    Ok(())
}
