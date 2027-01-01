use super::*;
use std::io::Write as _;
use zip::{ZipWriter, write::SimpleFileOptions};

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha1::digest(bytes))
}

fn contents(files: &[(&str, &str)]) -> Manifest {
    files
        .iter()
        .map(|(path, text)| {
            (
                PathBuf::from(path),
                PackFile {
                    hash: hash(text.as_bytes()),
                    project: None,
                },
            )
        })
        .collect()
}

fn write(root: &Path, path: &str, bytes: &str) -> Result<()> {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, bytes)?;
    Ok(())
}

#[test]
fn review_keeps_local_changes_by_default() -> Result<()> {
    let game = tempfile::tempdir()?;
    for (path, text) in [
        ("config/edit.toml", "my config"),
        ("config/untouched.toml", "old"),
        ("config/remove.toml", "old"),
        ("config/untracked.txt", "my addition"),
        ("config/collision.txt", "my addition"),
        ("config/stable.txt", "my config"),
        ("saves/QA/level.dat", "world"),
    ] {
        write(game.path(), path, text)?;
    }

    let old = contents(&[
        ("config/edit.toml", "old"),
        ("config/untouched.toml", "old"),
        ("config/remove.toml", "old"),
        ("config/deleted.toml", "old"),
        ("config/stable.txt", "old"),
    ]);
    let new = contents(&[
        ("config/edit.toml", "new"),
        ("config/untouched.toml", "new"),
        ("config/added.toml", "new"),
        ("config/collision.txt", "new"),
        ("config/deleted.toml", "new"),
        ("config/stable.txt", "old"),
    ]);
    let review = review_files(game.path(), &old, &new)?;

    assert_eq!(
        review
            .automatic
            .iter()
            .map(|file| file.path.to_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "config/added.toml",
            "config/remove.toml",
            "config/untouched.toml"
        ]
    );
    assert_eq!(
        review
            .conflicts
            .iter()
            .map(|conflict| conflict.kind)
            .collect::<Vec<_>>(),
        [
            PackConflictKind::LocalAddition,
            PackConflictKind::LocalDeletion,
            PackConflictKind::LocalEdit
        ]
    );
    assert_eq!(review.changes(&BTreeSet::new())?.len(), 3);
    let restored: PackFileReview = serde_json::from_slice(&serde_json::to_vec(&review)?)?;
    let mut selected = HashSet::from([
        PathBuf::from("config/added.toml"),
        PathBuf::from("config/untouched.toml"),
    ]);
    assert_eq!(restored.incoming(&BTreeSet::new())?, selected);
    selected.insert("config/edit.toml".into());
    assert_eq!(restored.incoming(&BTreeSet::from([2]))?, selected);
    assert!(restored.incoming(&BTreeSet::from([3])).is_err());

    let chosen = review.changes(&BTreeSet::from([2]))?;
    assert_eq!(chosen.last().unwrap().path, Path::new("config/edit.toml"));
    assert_eq!(chosen.last().unwrap().before, Some(hash(b"my config")));
    assert_eq!(chosen.last().unwrap().after, Some(hash(b"new")));
    assert_eq!(fs::read(game.path().join("saves/QA/level.dat"))?, b"world");
    assert!(review.changes(&BTreeSet::from([3])).is_err());

    Ok(())
}

#[test]
fn review_preserves_disabled_and_locally_changed_mods_when_renamed() -> Result<()> {
    let game = tempfile::tempdir()?;
    let before = Path::new("mods/example-1.jar");
    let after = Path::new("mods/example-2.jar");
    let mut old = contents(&[(before.to_str().unwrap(), "version one")]);
    let mut new = contents(&[(after.to_str().unwrap(), "version two")]);

    for file in old.values_mut().chain(new.values_mut()) {
        file.project = Some("ABCD".into());
    }

    write(game.path(), "mods/example-1.jar.disabled", "version one")?;
    let review = review_files(game.path(), &old, &new)?;
    assert!(review.conflicts.is_empty());
    let changes = review.changes(&BTreeSet::new())?;
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].path, Path::new("mods/example-1.jar.disabled"));
    assert!(changes[0].after.is_none());
    assert_eq!(changes[1].path, Path::new("mods/example-2.jar.disabled"));
    assert_eq!(changes[1].incoming.as_deref(), Some(after));
    assert_eq!(
        review.incoming(&BTreeSet::new())?,
        HashSet::from([after.to_owned()])
    );

    write(game.path(), "mods/example-1.jar.disabled", "modified bytes")?;
    let review = review_files(game.path(), &old, &new)?;
    assert_eq!(review.conflicts.len(), 1);
    assert_eq!(review.conflicts[0].kind, PackConflictKind::LocalEdit);
    assert!(review.changes(&BTreeSet::new())?.is_empty());
    assert_eq!(review.changes(&BTreeSet::from([0]))?.len(), 2);
    assert!(review.incoming(&BTreeSet::new())?.is_empty());
    assert_eq!(
        review.incoming(&BTreeSet::from([0]))?,
        HashSet::from([after.to_owned()])
    );

    // When the new file already exists, the only change is removing the old name.
    write(game.path(), "mods/example-1.jar.disabled", "version one")?;
    write(game.path(), "mods/example-2.jar", "version two")?;
    let review = review_files(game.path(), &old, &new)?;
    assert_eq!(review.automatic.len(), 1);
    assert!(review.incoming(&BTreeSet::new())?.is_empty());

    Ok(())
}

#[test]
fn ignores_pack_worlds_and_uses_client_override_hash() -> Result<()> {
    let archive = tempfile::NamedTempFile::new()?;
    let mut zip = ZipWriter::new(archive.reopen()?);
    zip.start_file(INDEX_NAME, SimpleFileOptions::default())?;
    zip.write_all(
        concat!(
            r#"{"name":"QA","formatVersion":1,"game":"minecraft","#,
            r#""dependencies":{"minecraft":"1.21.4"},"files":[]}"#,
        )
        .as_bytes(),
    )?;

    for (path, data) in [
        ("overrides/config/test", "common"),
        ("client-overrides/config/test", "client"),
        ("server-overrides/config/server", "server"),
        ("overrides/saves/Test/level.dat", "world"),
    ] {
        zip.start_file(path, SimpleFileOptions::default())?;
        zip.write_all(data.as_bytes())?;
    }

    zip.finish()?;
    let (game, loader, manifest) = archive_manifest(&mut ZipArchive::new(archive.reopen()?)?)?;
    assert_eq!(game, "1.21.4");
    assert!(loader.is_none());
    assert_eq!(manifest.len(), 1);
    assert_eq!(manifest[Path::new("config/test")].hash, hash(b"client"));
    assert!(safe_pack_update_path(Path::new("saves/Test/level.dat")).is_err());
    assert!(safe_pack_update_path(Path::new("config/../../instance.json")).is_err());

    Ok(())
}
