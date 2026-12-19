use super::*;
use anyhow::Result;

#[test]
fn counts_group_totals_once_and_sorts_instances_by_size() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();

    for (file, n) in [
        ("minecraft/assets/objects/22/object", 31),
        ("minecraft/versions/1.21.4/game.jar", 22),
        ("shared-game/game/mods/shared.jar", 11),
        ("instances/instance-a/instance.json", 2),
        ("instances/instance-b/world-backups/objects/backup", 13),
        ("instances/.game-use-locks/lock", 0),
        ("runtimes/java/bin/java", 17),
        ("download-objects/v1/test", 6),
        ("download-parts/a/part", 3),
        ("other/nested/entry", 2),
        ("options.json", 1),
    ] {
        let p = root.join(file);
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(p, vec![1; n])?;
    }

    let r = scan(root)?;
    assert_eq!(
        (r.usage.bytes, r.usage.files, r.usage.skipped),
        (108, 11, 0)
    );
    assert_eq!(r.other.bytes, 3);
    let group = |key: &str| r.folders.iter().find(|v| v.path == root.join(key)).unwrap();
    assert_eq!(group("minecraft").usage.bytes, 53);
    assert_eq!(group("shared-game").usage.bytes, 11);
    let instances = group("instances");
    assert_eq!(instances.children.len(), 2);
    assert_eq!(instances.usage.bytes, 15);
    assert!(instances.children[0].path.ends_with("instance-b"));
    assert_eq!(instances.children[0].usage.bytes, 13);
    let disk = r.capacity.unwrap();
    assert!(disk.total > 0 && disk.total >= disk.available);

    Ok(())
}

#[test]
fn missing_data_is_not_created_by_scan() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("not-created");
    assert_eq!(scan(&path)?.usage.files, 0);
    assert!(!path.exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn skips_links_at_all_depths_without_counting_external_data() -> Result<()> {
    use std::os::unix::fs::symlink;
    let t = tempfile::tempdir()?;
    let p = t.path().join("root");
    fs::create_dir_all(p.join("instances/instance-a/game"))?;
    fs::write(t.path().join("secret"), [0; 250])?;
    symlink(t.path(), p.join("shared-game"))?;
    symlink(
        t.path().join("secret"),
        p.join("instances/instance-a/game/file"),
    )?;
    symlink(&p, p.join("instances/instance-a/game/loop"))?;
    let r = scan(&p)?;
    assert_eq!((r.usage.bytes, r.usage.files, r.usage.skipped), (0, 0, 3));
    assert!(scan(&p.join("shared-game")).is_err());

    Ok(())
}
