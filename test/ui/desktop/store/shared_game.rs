use super::*;

#[test]
fn conflicting_pack_entries_keep_the_existing_game_files() -> Result<()> {
    let work = tempfile::tempdir()?;
    let shared = work.path().join("shared");
    let game = shared.join("game");
    let pack = work.path().join("pack");
    let destination = work.path().join("instances/instance-test");

    fs::create_dir_all(&game)?;
    fs::create_dir(&pack)?;
    fs::write(game.join("options.txt"), b"player settings")?;
    fs::write(pack.join("options.txt"), b"pack settings")?;
    fs::write(pack.join("additional.txt"), b"pack content")?;

    assert!(
        install_pack(
            &shared,
            &pack,
            &[],
            &HashMap::new(),
            &destination,
            || Ok(())
        )
        .is_err()
    );
    assert_eq!(fs::read(game.join("options.txt"))?, b"player settings");
    assert!(!game.join("additional.txt").exists());

    fs::write(pack.join("options.txt"), b"player settings")?;
    install_pack(
        &shared,
        &pack,
        &[],
        &HashMap::new(),
        &destination,
        || Ok(()),
    )?;
    assert_eq!(fs::read(game.join("additional.txt"))?, b"pack content");

    Ok(())
}

#[test]
fn failed_instance_publication_restores_shared_files_and_manifest() -> Result<()> {
    let root = tempfile::tempdir()?;
    let shared = root.path().join("shared-game");
    let destination = root.path().join("instances/instance-test");
    let source = root.path().join("pack");
    fs::create_dir_all(shared.join("game"))?;
    fs::create_dir_all(source.join("mods"))?;
    fs::write(source.join("mods/mod.jar"), b"mod")?;
    let record = ModRecord {
        name: "mod".into(),
        filename: "mod.jar".into(),
        project_id: "p".into(),
        version_id: "v".into(),
        version: "1".into(),
    };
    let result = install_pack(
        &shared,
        &source,
        &[record],
        &HashMap::new(),
        &destination,
        || {
            assert_eq!(mods::read_manifest(&shared)?.len(), 1);
            assert!(shared.join("game/mods/mod.jar").exists());
            anyhow::bail!("simulated rename failure")
        },
    );

    assert!(result.is_err());
    assert!(!shared.join("game/mods").exists());
    assert!(!shared.join("mods.json").exists());
    assert!(!shared.join(PENDING).exists());
    Ok(())
}

#[test]
fn restart_resolves_shared_merge_by_instance_publication() -> Result<()> {
    for committed in [false, true] {
        let root = tempfile::tempdir()?;
        let private = root.path().join("private");
        let data = root.path().join("external");
        let shared = data.join("shared-game");
        let destination = data.join("instances/instance-test");
        let other = private.join("instances/instance-test");
        fs::create_dir_all(&other)?;
        fs::write(other.join(CONFIG_FILE), b"{}")?;
        let source = root.path().join("pack");
        fs::create_dir_all(shared.join("game"))?;
        fs::create_dir_all(&source)?;
        fs::write(source.join("added"), b"pack")?;
        fs::write(source.join("custom"), b"pack")?;

        let interrupted = std::panic::catch_unwind(|| {
            let _ = install_pack(&shared, &source, &[], &HashMap::new(), &destination, || {
                if committed {
                    fs::create_dir_all(&destination)?;
                    fs::write(destination.join(CONFIG_FILE), b"{}")?;
                }
                panic!("interrupted");
            });
        });
        assert!(interrupted.is_err());
        assert!(shared.join(PENDING).exists());
        fs::write(shared.join("game/custom"), b"user")?;
        super::super::load_library_from(&private, Some(&data))?;
        recover(&shared)?;
        assert_eq!(shared.join("game/added").exists(), committed);
        assert_eq!(fs::read(shared.join("game/custom"))?, b"user");
        assert!(!shared.join(PENDING).exists());
    }
    Ok(())
}

#[test]
fn corrupt_pending_journal_cannot_redirect_rollback_to_existing_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let shared = root.path().join("shared-game");
    let game = shared.join("game");
    fs::create_dir_all(&game)?;
    fs::write(game.join("existing"), b"same")?;
    let hash = pack_file_hash(&game.join("existing"))?;
    let mut merge = Merge {
        instance: "instance-1".into(),
        before: None,
        after: vec![],
        directories: vec![],
        files: vec![("new-file".into(), hash)],
    };
    let checksum = snapshots::hash(&serde_json::to_vec(&merge)?);
    merge.files[0].0 = "existing".into();
    let pending = shared.join(PENDING);
    write(&pending, &Journal { checksum, merge })?;

    assert!(recover(&shared).is_err());
    assert_eq!(fs::read(game.join("existing"))?, b"same");
    assert!(pending.exists());
    Ok(())
}
