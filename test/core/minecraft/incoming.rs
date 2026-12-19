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
