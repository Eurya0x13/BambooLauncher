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
