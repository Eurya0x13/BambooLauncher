use super::*;

#[test]
fn new_versions_are_checked_without_revisiting_the_catalog() {
    let stamp = 50 * DAY;
    let mut index = Index::default();
    index.apply_check(
        &[
            ("26.3".into(), true),
            ("26.4-snapshot-1".into(), false),
            ("1.20.1".into(), true),
        ],
        stamp,
    );
    let catalog = ["26.4", "26.4-snapshot-1", "26.3", "1.20.1"].map(str::to_owned);
    assert_eq!(index.pending(&catalog, stamp + 3600), ["26.4"]);
    index.apply_check(&[("26.4".into(), true)], stamp + 3600);
    assert!(index.pending(&catalog, stamp + 3600).is_empty());
    assert_eq!(index.pending(&catalog, stamp + DAY), ["26.4-snapshot-1"]);
    assert_eq!(
        index.supported().collect::<Vec<_>>(),
        ["1.20.1", "26.3", "26.4"]
    );
}

#[test]
fn historical_checks_are_bounded_and_keep_the_newest_evidence() {
    let mut index = Index::default();
    let catalog: Vec<_> = (0..40).map(|version| format!("1.20.{version}")).collect();
    let first_check: Vec<_> = catalog
        .iter()
        .map(|version| (version.to_owned(), true))
        .collect();

    index.apply_check(&first_check, DAY);
    let next_check = index.pending(&catalog, 32 * DAY);
    assert_eq!(next_check.len(), HISTORY_BATCH);
    let version = next_check[0].clone();
    index.apply_check(&[(version.clone(), false)], 32 * DAY);
    index.apply_check(&[(version.clone(), true)], 31 * DAY);
    assert!(!index.supported().any(|game| game == version));
}

#[test]
fn cache_updates_merge_on_disk_and_recover_from_invalid_data() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("games.json");
    fs::write(&path, b"{ truncated")?;
    assert!(read(&path).is_empty());
    std::thread::scope(|threads| {
        let first = threads.spawn(|| {
            update(&path, |cache| {
                cache.apply_check(&[("1.20.1".into(), true)], DAY)
            })
        });
        let second = threads.spawn(|| {
            update(&path, |cache| {
                cache.apply_check(&[("26.3".into(), true)], DAY + 1)
            })
        });
        first.join().expect("first cache writer")?;
        second.join().expect("second cache writer")?;

        Ok::<_, anyhow::Error>(())
    })?;
    assert_eq!(
        read(&path).supported().collect::<Vec<_>>(),
        ["1.20.1", "26.3"]
    );

    Ok(())
}
