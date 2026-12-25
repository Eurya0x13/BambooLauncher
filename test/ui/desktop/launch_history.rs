use super::*;

#[test]
fn each_attempt_keeps_its_own_checks_and_changed_log() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let instance = fixture.path().join("instance");
    let content = fixture.path().join("content");
    let latest = content.join("game/logs/latest.log");

    fs::create_dir_all(latest.parent().unwrap())?;
    fs::write(&latest, "earlier game output")?;

    let first = Capture::new(&instance, &content);
    first.logs[1].archive(&first.directory)?;
    assert!(!first.directory.join(GAME_LOG).exists());

    fs::write(&latest, "first attempt wrote game output")?;
    first.logs[1].archive(&first.directory)?;
    store::write(
        &first.directory.join(REPORT),
        &test_report(&first, 1, Outcome::Exited),
    )?;

    let second = Capture::new(&instance, &content);
    fs::create_dir_all(&second.directory)?;
    second.logs[1].archive(&second.directory)?;
    store::write(
        &second.directory.join(REPORT),
        &test_report(&second, 2, Outcome::Failed),
    )?;

    let entries = read_history(&instance)?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].report.id, second.id);
    assert!(entries[0].game.is_none());
    assert_eq!(entries[1].report.id, first.id);
    assert_eq!(entries[1].report.checks[0].detail, "Java 21");
    assert_eq!(
        fs::read_to_string(entries[1].game.as_ref().unwrap())?,
        "first attempt wrote game output"
    );

    Ok(())
}

#[test]
fn log_preview_reads_only_the_tail_of_large_files() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join(GAME_LOG);
    let log = format!("{}\nlast full line\n", "x".repeat(PREVIEW_BYTES as usize));

    fs::write(&path, &log)?;

    assert_eq!(read_tail(&path)?, "last full line\n");
    assert_eq!(fs::read_to_string(path)?, log);

    Ok(())
}

fn test_report(capture: &Capture, started: i64, outcome: Outcome) -> Report {
    Report {
        id: capture.id,
        started,
        outcome,
        java: "Java 21".into(),
        integrity: true,
        checks: vec![Check {
            name: "JVM".into(),
            detail: "Java 21".into(),
            state: CheckState::Passed,
        }],
        warnings: Vec::new(),
        graphics: Vec::new(),
        graphics_runtime: Vec::new(),
        error: None,
    }
}

#[test]
fn crash_archive_is_scoped_to_one_launch_and_removal_preserves_originals() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let crashes = root.join("game/crash-reports");

    fs::create_dir_all(&crashes)?;
    let old = crashes.join("crash-old-client.txt");
    fs::write(&old, "old")?;
    File::open(&old)?.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1))?;
    let first = Capture::new(root, root);
    first.archive_crash()?;
    assert!(!first.directory.join(CRASH).exists());
    let crash = crashes.join("crash-new-client.txt");
    fs::write(&crash, "java.lang.OutOfMemoryError: Java heap space")?;
    File::open(&crash)?.set_modified(SystemTime::now())?;
    first.archive_crash()?;
    store::write(
        &first.directory.join(REPORT),
        &test_report(&first, 1, Outcome::Failed),
    )?;
    let second = Capture::new(root, root);
    fs::create_dir_all(&second.directory)?;
    store::write(
        &second.directory.join(REPORT),
        &test_report(&second, 2, Outcome::Exited),
    )?;
    let entries = read_history(root)?;
    assert_eq!(
        fs::read(entries[1].crash.as_ref().unwrap())?,
        fs::read(&crash)?
    );
    delete_record(root, first.id)?;
    assert!(old.is_file() && crash.is_file());
    assert_eq!(read_history(root)?[0].report.id, second.id);
    fs::write(second.directory.join("keep"), "custom")?;
    assert!(delete_record(root, second.id).is_err());
    assert!(second.directory.join(REPORT).exists());

    Ok(())
}

#[cfg(unix)]
#[test]
fn redirected_history_cannot_delete_another_instances_record() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let other = root.join("other");
    let capture = Capture::new(&other, &other);

    fs::create_dir_all(&capture.directory)?;
    store::write(
        &capture.directory.join(REPORT),
        &test_report(&capture, 1, Outcome::Exited),
    )?;
    std::os::unix::fs::symlink(other.join("logs"), root.join("logs"))?;
    assert!(delete_record(root, capture.id).is_err());
    assert!(capture.directory.join(REPORT).is_file());

    Ok(())
}

#[test]
fn archived_console_is_formatted_only_for_display() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join(OUTPUT_LOG);
    let log = "JVM ready\n<log4j:Event logger='net.optifine.Log' level='INFO' \
        thread='main'>\n<log4j:Message><![CDATA[[OptiFine] (Reflector) Class \
        not present: Example]]></log4j:Message>\n</log4j:Event>\n";

    fs::write(&path, log)?;
    assert_eq!(
        read_tail(&path)?,
        "JVM ready\n[main/INFO] [net.optifine.Log] [OptiFine] (Reflector) \
            Class not present: Example\n"
    );
    assert_eq!(fs::read_to_string(path)?, log);

    Ok(())
}

fn legacy_record(instance: &Path, started: i64) -> anyhow::Result<Capture> {
    let record = Capture::new(instance, instance);
    fs::create_dir_all(&record.directory)?;
    store::write(
        &record.directory.join(REPORT),
        &test_report(&record, started, Outcome::Exited),
    )?;
    for name in [OUTPUT_LOG, GAME_LOG, CRASH] {
        fs::write(record.directory.join(name), "archived")?;
    }
    Ok(record)
}

#[test]
fn first_successful_write_rotates_legacy_archive_but_keeps_playtime() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let old = (1..=12)
        .map(|n| legacy_record(root, n))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let stats = root.join("playtime.json");
    let legacy_stats = r#"{"launches":43,"total_ms":8451000,"last_start":1,"last_ms":0}"#;
    fs::write(&stats, legacy_stats)?;

    let (history, ids) = read_history_snapshot(root)?;
    assert_eq!(ids.len(), 12);
    assert!(old.iter().all(|record| ids.contains(&record.id)));
    assert_eq!(history.len(), 7);
    assert_eq!(history[0].report.started, 12);
    assert!(old.iter().all(|record| record.directory.exists()));

    let current = Capture::new(root, root);
    current.save_report(&test_report(&current, 13, Outcome::Preparing))?;
    current.save_report(&test_report(&current, 13, Outcome::Failed))?;
    let started: Vec<_> = read_history(root)?
        .iter()
        .map(|e| e.report.started)
        .collect();

    assert_eq!(started, [13, 12, 11, 10, 9, 8, 7]);
    assert_eq!(fs::read_dir(history_directory(root))?.count(), 7);
    assert!(old[..6].iter().all(|record| !record.directory.exists()));
    assert!(
        old[6..]
            .iter()
            .all(|record| record.directory.join(GAME_LOG).is_file())
    );
    assert_eq!(fs::read_to_string(stats)?, legacy_stats);
    assert_eq!(playtime::Stats::read(root)?.summary().unwrap().1, "2:20:51");
    Ok(())
}

#[test]
fn live_writers_and_shared_game_files_survive_rotation() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let shared = root.join("shared");
    let live = shared.join("game/logs/latest.log");
    fs::create_dir_all(live.parent().unwrap())?;
    fs::write(&live, "playing")?;
    let other = legacy_record(&shared, 1)?;
    let active = Capture::new(root, &shared);
    active.save_report(&test_report(&active, 1, Outcome::Started))?;

    for n in 2..=9 {
        let next = Capture::new(root, &shared);
        next.save_report(&test_report(&next, n, Outcome::Cancelled))?;
    }
    assert!(delete_record(root, active.id).is_err());
    assert!(active.directory.join(REPORT).is_file());
    assert_eq!(read_history(root)?.len(), 7);
    let path = active.directory.clone();
    drop(active);

    let next = Capture::new(root, &shared);
    next.save_report(&test_report(&next, 10, Outcome::Exited))?;
    assert!(!path.exists());
    assert_eq!(fs::read_dir(history_directory(root))?.count(), 7);
    assert!(other.directory.join(REPORT).is_file());
    assert_eq!(fs::read_to_string(live)?, "playing");
    Ok(())
}

#[test]
fn rotation_does_not_remove_unrecognized_files_or_invalid_reports() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let mixed = legacy_record(root, 1)?;
    let broken = legacy_record(root, 2)?;
    let obsolete = legacy_record(root, 3)?;
    fs::write(mixed.directory.join("personal.txt"), "private")?;
    fs::write(broken.directory.join(REPORT), "{")?;
    for n in 4..=9 {
        legacy_record(root, n)?;
    }

    let next = Capture::new(root, root);
    next.save_report(&test_report(&next, 10, Outcome::Exited))?;
    assert_eq!(read_history(root)?.len(), 7);
    assert!(mixed.directory.join(OUTPUT_LOG).is_file());
    assert!(mixed.directory.join("personal.txt").is_file());
    assert!(broken.directory.join(REPORT).is_file());
    assert!(!obsolete.directory.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn redirected_history_is_not_used_for_capture_or_rotation() -> anyhow::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let other = root.join("other");
    let old = legacy_record(&other, 1)?;
    std::os::unix::fs::symlink(other.join("logs"), root.join("logs"))?;
    let next = Capture::new(root, &other);
    assert!(
        next.save_report(&test_report(&next, 2, Outcome::Exited))
            .is_err()
    );
    assert!(!next.directory.exists());
    assert!(old.directory.join(REPORT).is_file());
    Ok(())
}
