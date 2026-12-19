use super::*;

fn config(path: &Path, version: &str) -> Result<()> {
    write(
        &path.join(CONFIG_FILE),
        &serde_json::json!({
            "name": "Pack QA",
            "version": "1.21.4",
            "icon": "bamboo",
            "pack": {
                "project_id": "project1",
                "version_id": version,
                "title": "Pack",
                "version": version,
                "icon": null
            }
        }),
    )
}

fn interrupted(directory: &Path) -> Result<()> {
    let game = directory.join("game");
    fs::create_dir_all(game.join("config"))?;
    fs::create_dir_all(game.join("saves/world"))?;
    let pending = directory.join(PENDING);
    fs::create_dir_all(pending.join("original"))?;
    let old = pending.join("original/0");
    let replaced = game.join("config/conflict.toml");
    let added = game.join("config/added.toml");

    fs::write(&old, "user edits")?;
    fs::write(&replaced, "new settings")?;
    fs::write(&added, "new default")?;
    fs::write(game.join("saves/world/level.dat"), "world")?;

    write(
        &pending.join(TRANSACTION),
        &Journal {
            project: "project1".into(),
            old_version: "before".into(),
            new_version: "after".into(),
            files: vec![
                FileUpdate {
                    path: "config/conflict.toml".into(),
                    before: Some(pack_file_hash(&old)?),
                    after: Some(pack_file_hash(&replaced)?),
                    keep_backup: true,
                },
                FileUpdate {
                    path: "config/added.toml".into(),
                    before: None,
                    after: Some(pack_file_hash(&added)?),
                    keep_backup: false,
                },
            ],
            mods_before: None,
        },
    )
}

#[test]
fn interrupted_pack_update_rolls_back_without_manipulating_saves() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "before")?;
    interrupted(path)?;
    recover_pack_update(path)?;
    assert_eq!(
        fs::read(path.join("game/config/conflict.toml"))?,
        b"user edits"
    );
    assert!(!path.join("game/config/added.toml").exists());
    assert_eq!(fs::read(path.join("game/saves/world/level.dat"))?, b"world");
    assert!(!pack_update_pending(path));

    Ok(())
}

#[test]
fn committed_pack_update_keeps_backups_of_displaced_local_files() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let path = instance.path();
    config(path, "after")?;
    interrupted(path)?;
    recover_pack_update(path)?;
    assert_eq!(
        fs::read(path.join("game/config/conflict.toml"))?,
        b"new settings"
    );
    assert_eq!(
        fs::read(path.join(BACKUPS).join("after/config/conflict.toml"))?,
        b"user edits"
    );
    assert_eq!(
        fs::read(path.join("game/config/added.toml"))?,
        b"new default"
    );
    assert!(!pack_update_pending(path));

    Ok(())
}
