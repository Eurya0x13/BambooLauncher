use super::*;
use tempfile::tempdir;
use zip::ZipArchive;

fn fixture(root: &Path) -> Result<ExportSource> {
    let directory = root.join("instance");
    fs::create_dir(&directory)?;
    let game = directory.join("game");
    for (path, data) in [
        ("mods/off.jar.disabled", "known Modrinth payload"),
        ("mods/local.jar", "local mod payload"),
        ("config/example.toml", "enabled = true"),
        ("saves/World/level.dat", "world"),
        ("saves/World/session.lock", "lock"),
        ("logs/latest.log", "private log"),
        ("libraries/library.jar", "game library"),
        ("usercache.json", "private user data"),
    ] {
        let file = game.join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, data)?;
    }

    Ok(ExportSource {
        name: "竹林 / 生存".into(),
        game: "1.20.1".into(),
        loader: Loader::Fabric,
        build: Some("0.16.10".into()),
        directory: directory.clone(),
        content: directory,
    })
}

fn inspect(path: &Path) -> Result<(Index, HashSet<String>)> {
    let mut archive = ZipArchive::new(File::open(path)?)?;
    let index = Index::read(&mut archive)?;
    let names = archive
        .file_names()
        .map(|name| name.map(|name| name.into_owned()))
        .collect::<std::result::Result<_, _>>()?;

    Ok((index, names))
}

#[test]
fn export_round_trips_modrinth_references_and_explicit_overrides() -> Result<()> {
    let temporary = tempdir()?;
    let source = fixture(temporary.path())?;
    let payload = source.content.join("game/mods/off.jar.disabled");
    let size = payload.metadata()?.len();
    let hashes = hash_file(&mut File::open(&payload)?, size)?;
    let plan = ExportPlan::scan_with(source, |requested| {
        assert!(requested.contains(&hashes.sha1.as_str()));

        Ok(serde_json::from_value(serde_json::json!({
            &hashes.sha1: { "files": [{
                "filename": "off.jar",
                "size": size,
                "url": "https://cdn.modrinth.com/data/12345678/versions/ABCDEFGH/off.jar",
                "primary": true,
                "hashes": &hashes,
            }] }
        }))?)
    })?;

    assert_eq!(plan.files().len(), 4);
    let defaults = plan.write(temporary.path(), ExportOptions::default())?;
    let (index, names) = inspect(&defaults)?;
    assert_eq!(names, [INDEX_NAME.to_owned()].into());
    assert_eq!(index.files.len(), 1);
    assert_eq!(index.files[0].path, "mods/off.jar.disabled");
    assert_eq!(index.files[0].hashes.sha512, hashes.sha512);
    assert_eq!(index.files[0].file_size, size);
    let mut archive = ZipArchive::new(File::open(&defaults)?)?;
    let (preview, _) = crate::minecraft::modrinth::inspect_local_pack(&mut archive)?;
    drop(archive);
    assert_eq!(preview.game, "1.20.1");
    assert_eq!(preview.loader.unwrap().build, "0.16.10");
    assert_eq!(preview.required_files, 1);

    let worlds = plan.write(
        temporary.path(),
        ExportOptions {
            saves: true,
            local: false,
        },
    )?;
    let (_, names) = inspect(&worlds)?;
    assert_eq!(
        names,
        [INDEX_NAME, "overrides/saves/World/level.dat"]
            .map(str::to_owned)
            .into()
    );

    let full = plan.write(
        temporary.path(),
        ExportOptions {
            saves: true,
            local: true,
        },
    )?;
    let (full_index, names) = inspect(&full)?;
    assert_ne!(full_index.version_id, index.version_id);
    assert_eq!(
        names,
        [
            INDEX_NAME,
            "overrides/saves/World/level.dat",
            "overrides/mods/local.jar",
            "overrides/config/example.toml",
        ]
        .map(str::to_owned)
        .into()
    );
    assert!(defaults.is_file());
    assert!(worlds.ends_with("竹林 _ 生存 (2).mrpack"));
    assert!(full.ends_with("竹林 _ 生存 (3).mrpack"));

    Ok(())
}

#[test]
fn offline_export_previews_local_files_and_rejects_changed_content() -> Result<()> {
    let temporary = tempdir()?;
    let source = fixture(temporary.path())?;
    let game = source.content.join("game");

    #[cfg(unix)]
    std::os::unix::fs::symlink(game.join("usercache.json"), game.join("config/external"))?;
    let plan = ExportPlan::scan_with(source, |_| anyhow::bail!("offline"))?;
    assert!(plan.lookup_failed);
    #[cfg(unix)]
    assert_eq!(plan.skipped_links, 1);
    assert!(
        plan.files()
            .iter()
            .all(|file| file.kind() != ExportFileKind::Reference)
    );
    fs::write(
        game.join("mods/local.jar"),
        "different content after review",
    )?;

    let output = temporary.path().join("exports");
    fs::create_dir(&output)?;
    let error = plan
        .write(
            &output,
            ExportOptions {
                saves: false,
                local: true,
            },
        )
        .expect_err("changed local content must be rejected");
    assert!(error.to_string().contains("mods/local.jar"), "{error:#}");
    assert_eq!(fs::read_dir(&output)?.count(), 0);
    assert!(plan.write(&output, ExportOptions::default())?.is_file());

    Ok(())
}
