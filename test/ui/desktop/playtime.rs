use super::*;

#[test]
fn only_confirmed_play_counts_and_repeated_reports_are_idempotent() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let failed = Clock::default();

    failed.stopped();
    failed.save(root, Uuid::new_v4())?;
    assert!(!root.join(FILE).exists());

    for n in 1..=2 {
        let clock = Clock::default();
        let record = Uuid::new_v4();
        let now = Instant::now();

        clock.start.set((now, n)).unwrap();
        clock
            .stop
            .set(now + std::time::Duration::from_secs(7))
            .unwrap();
        clock.save(root, record)?;
        clock.save(root, record)?;
    }

    let stats = Stats::read(root)?;
    assert_eq!(stats.launches, 2);
    assert_eq!(stats.total_ms, 14000);
    assert_eq!(stats.last_start, 2);

    Ok(())
}
