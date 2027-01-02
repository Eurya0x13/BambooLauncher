use super::*;
use zip::{ZipWriter, write::SimpleFileOptions};

fn sample(dir: &Path, name: &str, entries: &[&str]) -> Result<PathBuf> {
    let path = dir.join(name);
    let mut zip = ZipWriter::new(File::create(&path)?);

    for entry in entries {
        zip.start_file(*entry, SimpleFileOptions::default())?;
    }

    zip.finish()?;

    Ok(path)
}

#[test]
fn local_selection_resolves_mod_world_and_independent_pack_directories() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path();

    for (name, entries, kind) in [
        ("fabric.jar", &["fabric.mod.json"][..], Kind::Mod),
        ("forge.jar", &["META-INF/mods.toml"], Kind::Mod),
        ("legacy.litemod", &["litemod.json"], Kind::Mod),
        (
            "save.zip",
            &["Folder/level.dat"],
            Kind::World("Folder".into()),
        ),
        (
            "Test.zip",
            &["level.dat", "data/level.dat_old"],
            Kind::World("Test".into()),
        ),
        (
            "shade.zip",
            &["shaders/a.fsh"],
            Kind::Content(PackDirectory::ShaderPacks),
        ),
        (
            "data.zip",
            &["pack.mcmeta", "data/foo.txt"],
            Kind::Content(PackDirectory::DataPacks),
        ),
        (
            "skin.ZIP",
            &["pack.mcmeta", "assets/textures/moon.png"],
            Kind::Content(PackDirectory::ResourcePacks),
        ),
    ] {
        let path = sample(p, name, entries)?;
        let Selection::Items(items) = inspect(vec![path.clone()])? else {
            panic!()
        };

        assert_eq!(items[0].kind, kind);
        items[0].verify_source()?;
        fs::write(&path, b"changed")?;
        assert!(items[0].verify_source().is_err());
    }

    let dir = p.join("MyWorld");
    fs::create_dir(&dir)?;
    fs::write(dir.join("level.dat"), [])?;

    let Selection::Items(items) = inspect(vec![dir])? else {
        panic!()
    };

    assert_eq!(items[0].kind, Kind::World("MyWorld".into()));

    Ok(())
}

#[test]
fn unknown_or_ambiguous_archives_do_not_reach_installers() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path();

    for (name, entries) in [
        ("arbitrary.jar", &["README"][..]),
        ("bad.zip", &["pack.mcmeta", "../example.txt"]),
        ("multiple.zip", &["A/level.dat", "B/level.dat"]),
        ("bad.mrpack", &["pack.mcmeta"]),
        ("test.zip", &["assets/example.txt"]),
    ] {
        assert!(inspect(vec![sample(p, name, entries)?]).is_err());
    }

    assert!(
        inspect(vec![
            sample(p, "ok.jar", &["fabric.mod.json"])?,
            sample(p, "ok.zip", &["pack.mcmeta"])?
        ])
        .is_err()
    );

    Ok(())
}

#[test]
fn mrpack_open_and_drop_validate_required_files_before_confirmation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("竹林 & Friends (1).MRPACK");
    let file = serde_json::json!({
        "path": "mods/client.jar",
        "hashes": {"sha1": "a".repeat(40), "sha512": "b".repeat(128)},
        "downloads": ["https://cdn.modrinth.com/data/file"],
        "fileSize": 128,
    });
    let inspect_pack = |files: Vec<serde_json::Value>, overrides: &[&str]| -> Result<Selection> {
        let mut zip = ZipWriter::new(File::create(&path)?);
        zip.start_file("modrinth.index.json", SimpleFileOptions::default())?;
        serde_json::to_writer(
            &mut zip,
            &serde_json::json!({
                "formatVersion": 1, "game": "minecraft", "versionId": "1.0",
                "dependencies": {"minecraft": "1.20.1", "fabric-loader": "0.16.9"},
                "files": files,
            }),
        )?;
        for name in overrides {
            zip.start_file(*name, SimpleFileOptions::default())?;
        }
        drop(zip.finish()?);
        inspect(vec![path.clone()])
    };
    let Selection::Pack(pack) = inspect_pack(
        vec![file.clone()],
        &["overrides/options.txt", "client-overrides/options.txt"],
    )?
    else {
        panic!("expected pack preview");
    };
    assert_eq!(pack.title, "竹林 & Friends (1)");
    assert_eq!(pack.preview.required_files, 1);
    assert_eq!(pack.preview.loader.unwrap().build, "0.16.9");
    assert!(inspect(vec![path.clone(), path.clone()]).is_err());

    for name in ["mods/CON.jar", "mods/../bad.jar", "mods/client.jar:extra"] {
        let mut invalid = file.clone();
        invalid["path"] = name.into();
        assert!(inspect_pack(vec![invalid], &[]).is_err(), "{name}");
    }
    let mut duplicate = file.clone();
    duplicate["path"] = "Mods/CLIENT.jar".into();
    assert!(inspect_pack(vec![file.clone(), duplicate], &[]).is_err());
    let mut invalid = file;
    invalid["downloads"] = serde_json::json!([]);
    assert!(inspect_pack(vec![invalid], &[]).is_err());
    for overrides in [
        &["overrides/config/aux.txt"][..],
        &["client-overrides/../escape"],
        &["overrides/config/A.ini", "overrides/config/a.ini"],
    ] {
        assert!(inspect_pack(vec![], overrides).is_err(), "{overrides:?}");
    }
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    Ok(())
}
