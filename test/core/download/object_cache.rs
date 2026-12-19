use super::*;
use std::time::{Duration, SystemTime};

#[test]
fn eviction_obeys_both_limits_and_preserves_unowned_files() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let path = |n| root.join(format!("{n:040x}"));

    for i in 1..=4 {
        let file = File::create(path(i))?;
        file.set_len(10)?;
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + i * 10))?;
    }

    fs::write(root.join("unfinished.part"), "keep")?;
    fs::create_dir(path(5))?;
    trim(root, 30, 4)?;
    assert!(!path(1).exists() && path(2).exists());
    trim(root, 30, 1)?;
    assert!(!path(2).exists() && !path(3).exists());
    assert!(path(4).is_file() && path(5).is_dir());
    assert_eq!(fs::read(root.join("unfinished.part"))?, b"keep");

    Ok(())
}

#[test]
fn key_uses_the_strongest_digest_and_never_a_filename() {
    let cache = ObjectCache::new("objects".into());
    let weak = "A".repeat(40);
    let strong = "b".repeat(128);

    assert_eq!(
        cache.path(Expected::Sha1(&weak, None)).unwrap(),
        cache.root.join(weak.to_ascii_lowercase())
    );
    assert_eq!(
        cache.path(Expected::Sha1(&weak, Some(&strong))).unwrap(),
        cache.root.join(&strong)
    );
    assert!(cache.path(Expected::Sha1("../file", None)).is_none());
    assert!(
        cache
            .path(Expected::Sha1(&weak, Some(&"/".repeat(128))))
            .is_none()
    );
}

#[test]
fn replacement_keeps_a_pinned_reader_and_never_exposes_a_partial() -> anyhow::Result<()> {
    use std::io::Read;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let cache = ObjectCache::new(root.to_owned());
    let entry = cache.path(Expected::Sha1(&"0".repeat(40), None)).unwrap();
    let part = root.join("ticket.part");

    fs::write(&entry, b"old")?;
    let mut reader = File::open(&entry)?;
    fs::write(&part, b"n")?;
    assert_eq!(fs::read(&entry)?, b"old");
    fs::write(&part, b"new")?;
    super::super::run(async {
        cache.retain(&part, &entry, 3).await;
        Ok(())
    })?;
    let mut old = Vec::new();
    reader.read_to_end(&mut old)?;
    assert_eq!(old, b"old");
    assert_eq!(fs::read(entry)?, b"new");
    assert!(!part.exists());

    Ok(())
}
