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

#[test]
fn insufficient_space_keeps_original_and_allows_retry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("a/instances/instance-one");
    let target = temp.path().join("b");

    fs::create_dir_all(source.join("game"))?;
    fs::write(source.join("instance.json"), "{}")?;
    fs::write(source.join("game/data"), "1234")?;
    let error = relocate_inner(&source, &target, |_| Ok(5)).unwrap_err();
    assert_eq!(error.to_string(), tr!("目标存储空间不足。"));
    assert_eq!(fs::read(source.join("game/data"))?, b"1234");
    assert!(!target.join("instances/instance-one").exists());
    let dest = relocate_inner(&source, &target, |_| Ok(6))?;
    assert_eq!(fs::read(dest.join("game/data"))?, b"1234");
    assert!(!source.exists());

    Ok(())
}

#[test]
fn denied_read_after_staging_cleans_up_and_allows_retry() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("a/instances/instance-one");
    let target = temp.path().join("b");

    fs::create_dir_all(&source)?;
    fs::write(source.join("instance.json"), "{}")?;
    let data = source.join("world.dat");
    fs::write(&data, "save")?;
    let permissions = fs::metadata(&data)?.permissions();
    fs::set_permissions(&data, fs::Permissions::from_mode(0))?;

    // Privileged runners can bypass the mode bits.
    if File::open(&data).is_ok() {
        return Ok(());
    }

    let error = relocate(&source, &target).unwrap_err();
    assert_eq!(
        error.to_string(),
        tr!("无法访问实例或目标存储，请检查存储权限后重试。")
    );

    for entry in fs::read_dir(target.join("instances"))? {
        assert_eq!(entry?.file_name(), ".game-use-locks");
    }

    fs::set_permissions(&data, permissions)?;
    assert_eq!(fs::read(&data)?, b"save");
    let dest = relocate(&source, &target)?;
    assert_eq!(fs::read(dest.join("world.dat"))?, b"save");

    Ok(())
}
