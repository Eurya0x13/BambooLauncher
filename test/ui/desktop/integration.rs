use super::*;
use std::fs;

#[test]
fn custom_desktop_entries_are_never_replaced() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let apps = dir.path().join("applications");
    fs::create_dir(&apps)?;
    let file = apps.join("com.eurya0x13.BambooLauncher.mrpack.desktop");
    fs::write(&file, "user-defined")?;

    for on in [false, true] {
        assert!(register(dir.path(), Path::new("/tmp/bamboo"), on).is_err());
    }

    assert_eq!(fs::read_to_string(file)?, "user-defined");

    Ok(())
}

#[test]
fn association_lifecycle_keeps_existing_defaults() -> Result<()> {
    if [
        "update-desktop-database",
        "update-mime-database",
        "desktop-file-validate",
    ]
    .iter()
    .any(|tool| Command::new(tool).arg("--help").output().is_err())
    {
        return Ok(());
    }

    let dir = tempfile::tempdir()?;
    let apps = dir.path().join("applications");
    fs::create_dir(&apps)?;
    let defaults = apps.join("mimeapps.list");
    let content = "[Default Applications]\napplication/x-modrinth-modpack+zip=other.desktop\n";
    fs::write(&defaults, content)?;
    let exe = dir.path().join("Test Launcher");
    let file = apps.join("com.eurya0x13.BambooLauncher.mrpack.desktop");
    register(dir.path(), &exe, true)?;
    register(dir.path(), &exe, true)?;
    assert!(fs::read_to_string(&file)?.contains("\"--open\" %f"));
    assert!(
        Command::new("desktop-file-validate")
            .arg(&file)
            .status()?
            .success()
    );
    assert!(
        fs::read_to_string(apps.join("mimeinfo.cache"))?
            .contains("com.eurya0x13.BambooLauncher.mrpack.desktop")
    );
    register(dir.path(), &exe, false)?;
    register(dir.path(), &exe, false)?;
    assert!(!file.exists());
    assert_eq!(fs::read_to_string(&defaults)?, content);

    Ok(())
}
