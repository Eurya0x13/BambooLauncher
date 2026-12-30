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
