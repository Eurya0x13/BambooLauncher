use super::*;
use std::collections::HashSet;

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
    let dir = roots.downloads().cache()?.unwrap();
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

#[test]
fn global_cleanup_obeys_private_queue_and_keeps_unrecognized_files() -> Result<()> {
    let (_tmp, mut roots) = fixture()?;
    roots.private = roots.data.join("private");
    let cache = roots.downloads();
    let dir = cache.cache()?.unwrap();
    let downloaded = dir.join("8".repeat(64));
    let other = dir.join("readme");

    fs::write(&downloaded, b"verified")?;
    fs::write(&other, b"untouched")?;
    let before = cache.inspect()?.unwrap();
    assert_eq!(before.len(), 1);
    let ticket = roots.private.join("download-queue/job");
    fs::create_dir_all(&ticket)?;
    assert!(cache.inspect()?.is_none());
    assert!(cache.clean(&before).is_err());
    assert!(downloaded.is_file());
    fs::remove_dir(ticket)?;
    fs::write(&downloaded, b"replaced file")?;
    assert!(cache.clean(&before).is_err());
    cache.clean(&cache.inspect()?.unwrap())?;
    assert!(!downloaded.exists());
    assert!(other.is_file());
    assert!(roots.data.join("download-parts/task/unfinished").is_file());

    Ok(())
}

#[test]
fn global_cleanup_requires_the_same_collector_lock_as_downloads() -> Result<()> {
    let (_tmp, roots) = fixture()?;
    let cache = roots.downloads();
    let dir = cache.cache()?.unwrap();
    let downloaded = dir.join("f".repeat(40));

    fs::write(&downloaded, b"existing")?;
    let plan = cache.inspect()?.unwrap();
    let guard = store::lock(&dir.join("gc.lock"))?;
    assert!(cache.clean(&plan).is_err());
    assert!(downloaded.exists());
    drop(guard);
    cache.clean(&plan)?;
    assert!(!downloaded.exists());

    Ok(())
}

#[test]
fn cache_sweep_keeps_live_game_data_in_both_directory_modes() -> Result<()> {
    for shared in [false, true] {
        let (_tmp, mut roots) = fixture()?;
        if !shared {
            roots.content = roots.instance.clone();
        }

        let saves = roots.content.join("game/saves/Lake");
        fs::create_dir_all(&saves)?;
        let world = saves.join("level.dat");
        fs::write(&world, b"world")?;
        let cache = roots.downloads();
        let file = cache.cache()?.unwrap().join("3".repeat(40));
        fs::write(&file, b"reusable")?;
        let plan = roots.clone().scan()?.plan;
        assert_eq!(plan.count(), 1);
        roots.clean(&plan)?;
        assert!(!file.exists());
        assert_eq!(fs::read(world)?, b"world");
        assert_eq!(
            fs::read(roots.data.join("download-parts/task/unfinished"))?,
            b"part"
        );
    }

    Ok(())
}
