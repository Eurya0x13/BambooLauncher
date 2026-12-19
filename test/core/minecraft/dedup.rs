use super::*;

#[test]
fn shared_mod_files_can_be_renamed_and_written_independently() -> Result<()> {
    let root = if let Some(directory) = std::env::var_os("BAMBOO_TEST_DEDUP_DIR") {
        tempfile::tempdir_in(directory)?
    } else {
        tempfile::tempdir()?
    };

    let first = root.path().join("first");
    let second = root.path().join("second");

    fs::create_dir_all(first.join("game/mods"))?;
    fs::create_dir_all(second.join("game/mods"))?;
    let enabled = first.join("game/mods/test.jar");
    let disabled = second.join("game/mods/test.jar.disabled");
    let unique = second.join("game/mods/unique.jar");
    let data = vec![0x7a; 64 * 1024];

    fs::write(&enabled, &data)?;
    fs::write(&disabled, &data)?;
    fs::write(&unique, vec![0xaf; data.len()])?;
    let report = share_mod_data(&[first.clone(), second.clone()])?;
    assert_eq!(report.shared_files + report.skipped_files, 1);

    if std::env::var_os("BAMBOO_TEST_DEDUP_DIR").is_some() {
        assert_eq!(report.shared_files, 1);
    }

    assert_ne!(
        fs::metadata(&enabled)?.ino(),
        fs::metadata(&disabled)?.ino()
    );
    let renamed = second.join("game/mods/test.jar");
    fs::rename(&disabled, &renamed)?;
    fs::write(renamed, b"updated mod")?;
    assert_eq!(fs::read(enabled)?, data);
    assert_eq!(fs::read(unique)?, vec![0xaf; data.len()]);

    Ok(())
}
