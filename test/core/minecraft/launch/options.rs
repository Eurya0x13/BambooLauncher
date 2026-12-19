use super::*;

#[test]
fn android_defaults_only_seed_an_unconfigured_game_directory() -> Result<()> {
    let game = tempfile::tempdir()?;
    seed_android_options(game.path())?;
    let options = GameOptionsFile::open(game.path())?;
    assert_eq!(options.value("renderDistance"), Some("4"));
    assert_eq!(options.value("simulationDistance"), Some("5"));
    assert_eq!(options.value("graphicsMode"), Some("0"));
    assert_eq!(options.value("fullscreenResolution"), None);

    let authored = b"renderDistance:12\ngraphicsMode:1\ncustom:key\n";
    fs::write(game.path().join("options.txt"), authored)?;
    seed_android_options(game.path())?;
    assert_eq!(fs::read(game.path().join("options.txt"))?, authored);

    Ok(())
}

#[test]
fn legacy_vbo_default_respects_existing_options() -> Result<()> {
    let game = tempfile::tempdir()?;
    let path = game.path().join("options.txt");
    let original = "renderDistance:4\n";

    fs::write(&path, original)?;
    GameOptionsFile::open(game.path())?.set_default("useVbo", "true")?;
    assert_eq!(
        fs::read_to_string(&path)?,
        format!("{original}useVbo:true\n")
    );

    let explicit = "renderDistance:4\nuseVbo:false\n";
    fs::write(&path, explicit)?;
    GameOptionsFile::open(game.path())?.set_default("useVbo", "true")?;
    assert_eq!(fs::read_to_string(&path)?, explicit);

    Ok(())
}

#[test]
fn language_replaces_only_its_key_and_keeps_unrelated_bytes() -> Result<()> {
    let game = tempfile::tempdir()?;
    let path = game.path().join("options.txt");
    fs::write(
        &path,
        "version:3953\r\nlang:fr_fr\r\nmod:keep:colon\r\nlang:de_de\r\nfullscreen:true",
    )?;
    GameOptionsFile::open(game.path())?.set("lang", Some("zh_cn"))?;
    assert_eq!(
        fs::read_to_string(&path)?,
        "version:3953\r\nlang:zh_cn\r\nmod:keep:colon\r\nfullscreen:true"
    );
    GameOptionsFile::open(game.path())?.set("fullscreen", None)?;
    assert_eq!(
        fs::read_to_string(&path)?,
        "version:3953\r\nlang:zh_cn\r\nmod:keep:colon\r\n"
    );

    Ok(())
}
