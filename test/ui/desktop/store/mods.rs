use super::*;
use crate::minecraft::Loader;

#[test]
fn installing_does_not_overwrite_an_existing_mod_and_restores_disabled_state() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let directory = scratch.path();
    let mut instance = Instance::new(1, "Test".into(), "1.20.1".into(), Loader::Fabric, None);

    instance.directory = Some(directory.to_owned());
    let record = ModRecord {
        project_id: "TestMod1".into(),
        version_id: "Version1".into(),
        name: "Test Mod".into(),
        version: "1.0".into(),
        filename: "test.jar".into(),
    };
    let (active, disabled) = mod_paths(directory, &record)?;
    fs::create_dir_all(active.parent().unwrap())?;
    fs::write(&active, b"existing")?;
    let stage = || -> Result<StagedMods> {
        let directory = tempfile::tempdir_in(directory)?;
        fs::write(directory.path().join(&record.filename), b"downloaded")?;

        Ok(StagedMods {
            directory,
            records: vec![record.clone()],
        })
    };
    assert!(install_mods(&instance, stage()?).is_err());
    assert_eq!(fs::read(&active)?, b"existing");
    assert_eq!(
        installed(directory)?[0].record,
        ModRecord::local("test.jar")
    );
    fs::remove_file(&active)?;
    install_mods(&instance, stage()?)?;
    assert!(installed(directory)?[0].enabled);
    set_mod_enabled(directory, &record, false)?;
    assert!(!installed(directory)?[0].enabled);
    assert_eq!(fs::read(&disabled)?, b"downloaded");
    remove_mod(directory, &record)?;
    assert!(installed(directory)?.is_empty());
    assert!(!disabled.exists());

    Ok(())
}

#[test]
fn manually_added_jar_can_be_toggled_and_removed_without_a_manifest() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let mods = root.join("game/mods");

    fs::create_dir_all(&mods)?;
    fs::write(mods.join("manually-added.jar.disabled"), b"disabled")?;
    fs::write(mods.join("readme.txt"), b"metadata")?;
    assert!(!root.join(MANIFEST).exists());
    let found = installed(root)?;
    assert_eq!(found.len(), 1);
    assert!(!found[0].enabled);
    let record = &found[0].record;
    set_mod_enabled(root, record, true)?;
    assert!(installed(root)?[0].enabled);
    remove_mod(root, record)?;
    assert!(installed(root)?.is_empty());
    assert!(mods.join("readme.txt").is_file());

    Ok(())
}
