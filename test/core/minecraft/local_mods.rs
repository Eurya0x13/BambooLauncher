use super::*;
use sha1::{Digest as _, Sha1};

#[test]
fn modrinth_reuses_a_disabled_mod_by_content_with_an_independent_copy() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("instances/instance-source");
    let target = root.path().join("instances/instance-target");
    for directory in [&source, &target] {
        fs::create_dir_all(directory.join("game/mods"))?;
        fs::write(directory.join("instance.json"), b"{}")?;
    }
    let original = source.join("game/mods/renamed.jar.disabled");
    let contents = b"verified";
    fs::write(&original, contents)?;
    fs::write(target.join("game/mods/same.jar"), contents)?;
    fs::write(source.join("game/mods/unrelated.jar"), b"short")?;
    fs::write(source.join("game/mods/not-a-mod.txt"), contents)?;
    let mut file = FileSpec::new(
        "canonical.jar".into(),
        "canonical.jar".into(),
        String::new(), // A cache miss must fail before making a network request.
        format!("{:x}", Sha1::digest(contents)),
        Some(contents.len() as u64),
    );
    let control = Control::default();
    LocalModFiles::attach(root.path(), Some(&target), [&mut file], &control)?;
    assert_eq!(
        file.local_mod_files.as_ref().unwrap().candidates(file.size),
        std::slice::from_ref(&original)
    );

    let staged = tempfile::tempdir_in(&target)?;
    file.fetch(
        &super::super::files::agent(),
        staged.path(),
        &control,
        Some(0),
    )?;
    assert_eq!(control.snapshot().files, 1);
    assert_eq!(control.snapshot().bytes, contents.len() as u64);
    let installed = staged.path().join("canonical.jar");
    assert_eq!(fs::read(&installed)?, contents);
    fs::write(installed, b"new mod version")?;
    assert_eq!(fs::read(&original)?, contents);
    Ok(())
}

#[cfg(unix)]
#[test]
fn local_candidates_ignore_symlinked_mod_files_and_instance_folders() -> Result<()> {
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let directory = root.path().join("instances/instance-real");
    for path in [&directory, outside.path()] {
        fs::create_dir_all(path.join("game/mods"))?;
        fs::write(path.join("instance.json"), b"{}")?;
    }
    let file = outside.path().join("game/mods/other.jar");
    fs::write(&file, b"other")?;
    std::os::unix::fs::symlink(&file, directory.join("game/mods/symlink.jar"))?;
    std::os::unix::fs::symlink(outside.path(), root.path().join("instances/instance-link"))?;
    let mut sources = LocalModFiles::default();
    sources.scan(root.path(), None, &HashSet::from([5]), &Control::default())?;
    assert!(sources.candidates(Some(5)).is_empty());
    Ok(())
}
