use super::*;

#[test]
fn conflicting_pack_entries_keep_the_existing_game_files() -> Result<()> {
    let work = tempfile::tempdir()?;
    let shared = work.path().join("shared");
    let game = shared.join("game");
    let pack = work.path().join("pack");

    fs::create_dir_all(&game)?;
    fs::create_dir(&pack)?;
    fs::write(game.join("options.txt"), b"player settings")?;
    fs::write(pack.join("options.txt"), b"pack settings")?;
    fs::write(pack.join("additional.txt"), b"pack content")?;

    assert!(install_pack(&shared, &pack, &[]).is_err());
    assert_eq!(fs::read(game.join("options.txt"))?, b"player settings");
    assert!(!game.join("additional.txt").exists());

    fs::write(pack.join("options.txt"), b"player settings")?;
    install_pack(&shared, &pack, &[])?;
    assert_eq!(fs::read(game.join("additional.txt"))?, b"pack content");

    Ok(())
}
