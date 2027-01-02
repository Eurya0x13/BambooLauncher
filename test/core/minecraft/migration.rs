use super::*;
use std::io::Write as _;

#[test]
fn discovers_multiple_versions_with_shared_or_isolated_content() -> Result<()> {
    let from = tempfile::tempdir()?;
    let game = from.path().join(".minecraft");
    let original = game.join("versions/1.20.1");
    let forge = game.join("versions/Forge Test");
    let custom = game.join("versions/Unknown");

    for folder in [&original, &forge, &custom] {
        fs::create_dir_all(folder)?;
    }

    fs::create_dir(forge.join("mods"))?;
    fs::write(original.join("1.20.1.json"), br#"{"id":"1.20.1"}"#)?;
    fs::write(
        forge.join("Forge Test.json"),
        concat!(
            r#"{"id":"Forge-Test","inheritsFrom":"1.20.1","#,
            r#""libraries":[{"name":"net.minecraftforge:forge:1.20.1-47.1.106"}]}"#,
        )
        .as_bytes(),
    )?;
    fs::write(
        custom.join("Unknown.json"),
        br#"{"id":"Unknown","inheritsFrom":"1.20.1"}"#,
    )?;
    let found = discover(&WorldSource::from(from.path().to_owned()))?;
    assert_eq!(found.profiles.len(), 2);
    assert_eq!(found.unsupported.len(), 1);
    assert_eq!(found.profiles[0].directory, game.canonicalize()?);
    assert!(found.profiles[0].loader.is_none());
    assert_eq!(found.profiles[1].directory, forge.canonicalize()?);
    let loader = found.profiles[1].loader.as_ref().unwrap();
    assert_eq!(loader.loader, Loader::Forge);
    assert_eq!(loader.build, "47.1.106");

    Ok(())
}

#[test]
fn prism_metadata_is_detected_from_instance_or_game_folder() -> Result<()> {
    let from = tempfile::tempdir()?;
    fs::write(
        from.path().join("mmc-pack.json"),
        concat!(
            r#"{"components":[{"uid":"net.minecraft","version":"1.21.1"},"#,
            r#"{"uid":"org.lwjgl3","version":"3.3.3"},"#,
            r#"{"uid":"net.fabricmc.fabric-loader","version":"0.16.5"}]}"#,
        )
        .as_bytes(),
    )?;
    let game = from.path().join(".minecraft");
    fs::create_dir(&game)?;

    for root in [from.path(), &game] {
        let found = discover(&WorldSource::from(root.to_owned()))?;
        let profile = &found.profiles[0];
        assert_eq!(profile.game, "1.21.1");
        assert_eq!(profile.loader.as_ref().unwrap().loader, Loader::Fabric);
        assert_eq!(profile.directory, game.canonicalize()?);
    }

    Ok(())
}

#[test]
fn copy_options_are_independent_and_do_not_reuse_source_files() -> Result<()> {
    let from = tempfile::tempdir()?;
    let to = tempfile::tempdir()?;
    fs::create_dir_all(from.path().join("saves/World/datapacks"))?;
    fs::write(from.path().join("saves/World/level.dat"), b"level")?;
    fs::write(from.path().join("saves/World/datapacks/local.zip"), b"pack")?;
    fs::create_dir(from.path().join("mods"))?;
    fs::write(from.path().join("mods/local.jar.disabled"), b"mod")?;
    fs::write(from.path().join("launcher_accounts.json"), b"private")?;

    for (saves, content) in [(false, false), (false, true), (true, false), (true, true)] {
        let game = to.path().join(format!("{saves}-{content}"));
        fs::create_dir(&game)?;
        copy_game(from.path(), &game, saves, content, |_| Ok(()))?;
        assert_eq!(
            game.join("saves/World/datapacks/local.zip").is_file(),
            saves
        );
        let jar = game.join("mods/local.jar.disabled");
        assert_eq!(jar.is_file(), content);
        assert!(!game.join("launcher_accounts.json").exists());

        if content {
            fs::write(jar, b"replacement")?;
        }
    }

    assert_eq!(
        fs::read(from.path().join("mods/local.jar.disabled"))?,
        b"mod"
    );

    Ok(())
}

#[test]
fn local_jars_are_validated_before_the_install_transaction() -> Result<()> {
    let from = tempfile::tempdir()?;
    let to = tempfile::tempdir()?;
    let jar = from.path().join("fancy.jar");
    let mut zip = zip::ZipWriter::new(File::create(&jar)?);

    zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())?;
    zip.write_all(b"{}")?;
    zip.finish()?;
    let args = LocalMods {
        directory: to.path().to_owned(),
        files: vec![jar.into()],
        loader: Loader::Fabric,
    };
    let staged = stage_local_mods(&args, &Control::default())?;
    assert_eq!(staged.records[0].name, "fancy");
    assert!(staged.directory.path().join("fancy.jar").is_file());

    let broken = from.path().join("broken.jar");
    fs::write(&broken, b"not a ZIP")?;
    assert!(
        stage_local_mods(
            &LocalMods {
                files: vec![broken.into()],
                ..args
            },
            &Control::default()
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(to.path())?.count(), 1);

    Ok(())
}

#[test]
fn xmcl_discovery_uses_the_selected_directory_and_ignores_stored_paths() -> Result<()> {
    let from = tempfile::tempdir()?;
    fs::write(
        from.path().join("instance.json"),
        concat!(
            r#"{"name":"Realm","path":"/somewhere/else","#,
            r#""runtime":{"minecraft":"1.21.1","neoForged":"21.1.85","#,
            r#""forge":""}}"#,
        )
        .as_bytes(),
    )?;
    let found = discover(&WorldSource::from(from.path().to_owned()))?;
    let profile = &found.profiles[0];
    assert_eq!(profile.name, "Realm");
    assert_eq!(profile.directory, from.path().canonicalize()?);
    assert_eq!(profile.loader.as_ref().unwrap().loader, Loader::NeoForge);

    Ok(())
}

#[test]
fn managed_copy_includes_pack_specific_content_without_runtime_cache() -> Result<()> {
    let from = tempfile::tempdir()?;
    let to = tempfile::tempdir()?;
    fs::create_dir(from.path().join("patchouli_books"))?;
    fs::write(from.path().join("patchouli_books/guide.json"), b"guide")?;
    fs::create_dir(from.path().join(".fabric"))?;
    fs::write(from.path().join(".fabric/cache"), b"cached file")?;
    fs::create_dir(from.path().join("saves"))?;
    copy_managed_game(from.path(), to.path(), false, true)?;
    assert_eq!(
        fs::read(to.path().join("patchouli_books/guide.json"))?,
        b"guide"
    );
    assert!(!to.path().join(".fabric").exists());
    assert!(!to.path().join("saves").exists());

    Ok(())
}

#[test]
fn local_pack_summary_reads_both_manifest_formats_and_counts_only_required_files() -> Result<()> {
    let from = tempfile::tempdir()?;
    let modrinth = from.path().join("test.mrpack");
    let mut zip = zip::ZipWriter::new(File::create(&modrinth)?);

    zip.start_file(
        "modrinth.index.json",
        zip::write::SimpleFileOptions::default(),
    )?;
    serde_json::to_writer(
        &mut zip,
        &serde_json::json!({
            "name": "Local Modrinth", "versionId": "1.0", "formatVersion": 1,
            "game": "minecraft", "dependencies": {"minecraft": "1.20.1", "fabric-loader": "0.18.4"},
            "files": [{
                "path": "mods/local.jar",
                "hashes": {"sha1": "a".repeat(40), "sha512": "b".repeat(128)},
                "downloads": ["https://cdn.modrinth.com/data/file"],
                "fileSize": 1,
            }, {
                "path": "mods/server.jar", "hashes": {"sha1": "", "sha512": ""},
                "downloads": [], "fileSize": 1, "env": {"client": "unsupported"},
            }],
        }),
    )?;
    zip.finish()?;
    let mrpack = LocalPack::open(modrinth.into())?;
    assert!(matches!(mrpack.format, PackFormat::Modrinth));
    assert_eq!(mrpack.title, "Local Modrinth");
    assert_eq!(mrpack.preview.version, "1.0");
    assert_eq!(mrpack.preview.required_files, 1);
    assert_eq!(
        mrpack.preview.loader.as_ref().unwrap().loader,
        Loader::Fabric
    );

    let curseforge = from.path().join("test.zip");
    let mut zip = zip::ZipWriter::new(File::create(&curseforge)?);
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())?;
    zip.write_all(
        concat!(
            r#"{"name":"Local CurseForge","version":"2.0","#,
            r#""manifestType":"minecraftModpack","manifestVersion":1,"#,
            r#""minecraft":{"version":"1.20.1","#,
            r#""modLoaders":[{"id":"forge-47.1.106","primary":true}]},"#,
            r#""overrides":"overrides","files":[{"projectID":123,"#,
            r#""fileID":456,"required":true},{"projectID":124,"fileID":457,"#,
            r#""required":false}]}"#,
        )
        .as_bytes(),
    )?;
    zip.finish()?;
    let cf = LocalPack::open(curseforge.into())?;
    assert!(matches!(cf.format, PackFormat::CurseForge));
    assert_eq!(cf.title, "Local CurseForge");
    assert_eq!(cf.preview.required_files, 1);
    assert_eq!(cf.preview.loader.as_ref().unwrap().build, "47.1.106");

    Ok(())
}
