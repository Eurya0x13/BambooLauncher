use super::*;
fn fixture() -> Result<(tempfile::TempDir, Roots)> {
    let tmp = tempfile::tempdir()?;
    let data = tmp.path().to_path_buf();
    let roots = Roots {
        instance: data.join("instance"),
        content: data.join("shared"),
        private: data.clone(),
        data,
    };
    for dir in [
        &roots.instance,
        &roots.content,
        &roots.data.join("download-objects/v1"),
        &roots.data.join("download-parts/task"),
    ] {
        fs::create_dir_all(dir)?;
    }
    fs::write(roots.instance.join("mine"), b"own")?;
    fs::write(roots.content.join("shared"), b"shared")?;
    fs::write(roots.data.join("download-parts/task/unfinished"), b"part")?;
    Ok((tmp, roots))
}
#[test]
fn protect_paused_downloads_and_revalidate_before_cleaning() -> Result<()> {
    let (_tmp, roots) = fixture()?;
    let dir = roots.cache()?.unwrap();
    let file = dir.join("a".repeat(40));
    fs::write(&file, b"reusable")?;
    fs::write(dir.join("user"), b"other")?;
    let before = roots.clone().scan()?;
    assert_eq!(before.lines[0].1, 3);
    assert_eq!(before.lines[1].1, 6);
    assert_eq!(before.plan.bytes(), 8);
    let task = roots.private.join("download-queue/test");
    fs::create_dir_all(&task)?;
    assert_eq!(roots.clone().scan()?.plan.count(), 0);
    assert!(roots.clean(&before.plan).is_err());
    fs::remove_dir(task)?;
    fs::write(&file, b"new")?;
    assert!(roots.clean(&before.plan).is_err());
    roots.clean(&roots.clone().scan()?.plan)?;
    assert!(!file.exists());
    assert!(dir.join("user").exists());
    assert!(roots.data.join("download-parts/task/unfinished").exists());
    assert!(roots.content.join("shared").exists());
    Ok(())
}
#[test]
fn missing_or_corrupt_manifests_do_not_authorize_new_cleanup() -> Result<()> {
    let (_tmp, roots) = fixture()?;
    let root = roots.content.join("world-backups");
    let objects = snapshots::Objects::open({
        fs::create_dir(&root)?;
        &root
    })?;
    let blob = objects.store(&roots.content.join("shared"))?;
    let preview = roots.clone().scan()?.plan;
    assert_eq!(preview.bytes(), 6);
    let broken = root.join("records/broken.json");
    fs::write(&broken, b"bad")?;
    assert!(roots.clean(&preview).is_err());
    assert!(root.join("objects").join(&blob.hash).exists());
    fs::remove_file(broken)?;
    roots.clean(&preview)?;
    assert!(!root.join("objects").join(&blob.hash).exists());
    Ok(())
}
#[test]
fn a_new_reference_invalidates_cleanup_approval() -> Result<()> {
    let (_tmp, roots) = fixture()?;
    let objects = snapshots::Objects::open(&roots.content)?;
    let blob = objects.store(&roots.content.join("shared"))?;
    let preview = objects.unused(&HashSet::new(), None)?;
    let active = HashSet::from([blob.hash.as_str()]);
    assert!(objects.unused(&active, Some(&preview)).is_err());
    objects.copy(&blob, std::io::sink())?;
    Ok(())
}
