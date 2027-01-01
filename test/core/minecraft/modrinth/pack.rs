use std::io::{Cursor, Write};

use serde_json::json;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;

fn archive(entries: &[(&str, &str)]) -> Result<ZipArchive<Cursor<Vec<u8>>>> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for &(path, contents) in entries {
        writer.start_file(path, SimpleFileOptions::default())?;
        writer.write_all(contents.as_bytes())?;
    }

    Ok(ZipArchive::new(writer.finish()?)?)
}

#[test]
fn installs_the_pinned_runtime_and_only_required_client_files() -> Result<()> {
    let file = |path, env: serde_json::Value| {
        json!({
            "path": path,
            "env": env,
            "hashes": {"sha1":"a".repeat(40), "sha512":"b".repeat(128)},
            "downloads": ["https://cdn.modrinth.com/data/file"],
            "fileSize": 128,
        })
    };
    let manifest = json!({
        "formatVersion": 1,
        "game": "minecraft",
        "dependencies": {"minecraft": "1.20.1", "fabric-loader": "0.14.23"},
        "files": [
            file("mods/shared.jar", json!(null)),
            file("mods/client.jar", json!({"client":"required","server":"unsupported"})),
            file("mods/server.jar", json!({"client":"unsupported","server":"required"})),
            file("mods/optional.jar", json!({"client":"optional","server":"optional"}))
        ]
    });
    let mut archive = archive(&[(INDEX_NAME, &manifest.to_string())])?;
    let mut index = Index::read(&mut archive)?;
    let (game, loader) = index.runtime()?;

    assert_eq!(game, "1.20.1");
    let loader = loader.unwrap();
    assert_eq!(loader.loader, Loader::Fabric);
    assert_eq!(loader.build, "0.14.23");
    index.dependencies.insert("forge".into(), "47.4.0".into());
    assert!(index.runtime().is_err());
    let files: Vec<_> = index
        .client_files()?
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(
        files,
        [
            PathBuf::from("mods/shared.jar"),
            PathBuf::from("mods/client.jar")
        ]
    );

    Ok(())
}

#[test]
fn selected_update_stages_only_the_winning_source_for_each_incoming_path() -> Result<()> {
    let mut pack = archive(&[
        ("overrides/config/example.txt", "shared"),
        ("client-overrides/config/example.txt", "client"),
        ("overrides/config/unchanged.txt", "keep local"),
        ("overrides/config/new.txt", "added"),
    ])?;
    let mut overrides = Overrides::read(&mut pack, "overrides", Some("client-overrides"))?;
    let mut files = [
        "config/example.txt",
        "mods/updated.jar",
        "mods/unchanged.jar",
    ]
    .into_iter()
    .map(|path| {
        FileSpec::new(
            path.into(),
            path.into(),
            String::new(),
            "a".repeat(40),
            Some(1),
        )
    })
    .collect();
    let paths = HashSet::from([
        PathBuf::from("config/example.txt"),
        PathBuf::from("config/new.txt"),
        PathBuf::from("mods/updated.jar"),
    ]);
    select_update_files(paths, &mut files, &mut overrides)?;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, Path::new("mods/updated.jar"));
    assert_eq!(overrides.entries().count(), 2);
    let root = tempfile::tempdir()?;
    overrides.apply(
        &mut pack,
        root.path(),
        &mut HashMap::new(),
        &Control::default(),
    )?;
    assert_eq!(fs::read(root.path().join("config/example.txt"))?, b"client");
    assert_eq!(fs::read(root.path().join("config/new.txt"))?, b"added");
    assert!(!root.path().join("config/unchanged.txt").exists());

    let mut overrides = Overrides::read(&mut pack, "overrides", Some("client-overrides"))?;
    select_update_files(HashSet::new(), &mut files, &mut overrides)?;
    assert!(files.is_empty());
    assert_eq!(overrides.entries().count(), 0);
    let missing = HashSet::from([PathBuf::from("mods/missing.jar")]);
    assert!(select_update_files(missing, &mut files, &mut overrides).is_err());
    Ok(())
}

#[test]
fn applies_the_client_layer_after_shared_overrides_with_safe_paths() -> Result<()> {
    let mut pack = archive(&[
        ("client-overrides/config/example.txt", "client"),
        ("server-overrides/config/server.txt", "server only"),
        ("overrides/config/example.txt", "shared"),
        ("overrides/mods/附带.jar", "bundled jar"),
    ])?;
    let directory = tempfile::tempdir()?;
    let control = Control::default();
    let mut hashes = HashMap::from([(PathBuf::from("mods/附带.jar"), "previous".into())]);

    let applied = Overrides::read(&mut pack, "overrides", Some("client-overrides"))?.apply(
        &mut pack,
        directory.path(),
        &mut hashes,
        &control,
    )?;
    assert_eq!(
        fs::read_to_string(directory.path().join("config/example.txt"))?,
        "client"
    );
    assert!(!directory.path().join("config/server.txt").exists());
    assert!(hashes.is_empty());
    assert_eq!(
        applied[Path::new("config/example.txt")],
        super::update::pack_file_hash(&directory.path().join("config/example.txt"))?
    );
    let records = installed_mods(directory.path(), &hashes, &control)?;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].filename, "附带.jar");
    assert!(
        Overrides::read(
            &mut archive(&[("overrides/../escape.txt", "unsafe")])?,
            "overrides",
            Some("client-overrides"),
        )
        .is_err()
    );

    for name in [
        "../escape",
        "C:/escape",
        "/escape",
        "mods\\escape",
        "mods/NUL.txt",
        "mods/./unsafe",
        "config//unsafe",
    ] {
        assert!(pack_path(name).is_err(), "{name}");
    }

    Ok(())
}
