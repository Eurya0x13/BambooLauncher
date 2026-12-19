use super::*;

#[test]
fn only_absolute_user_programs_are_accepted() {
    assert!(argv("  ").unwrap().is_none());

    for raw in ["relative --arg", "cmd\nother", "\"broken", "bad\0arg"] {
        assert!(argv(raw).is_err());
    }

    #[cfg(unix)]
    let tool = "/my tools/app";
    #[cfg(windows)]
    let tool = r"C:\my tools\app.exe";
    let line = format!(r#""{tool}" "a b" "$HOME" ";" "*""#);

    assert_eq!(
        argv(&line).unwrap().unwrap(),
        [tool, "a b", "$HOME", ";", "*"]
    );
    let old: crate::minecraft::settings::GlobalSettings = serde_json::from_str("{}").unwrap();
    assert!(old.commands.is_empty());
}

#[cfg(unix)]
#[test]
fn timeout_cancel_and_exit_status_are_distinct() {
    let control = Control::default();
    let fail = run(
        &mut Command::new("/usr/bin/false"),
        &control,
        Duration::from_secs(2),
    );
    assert!(fail.unwrap_err().to_string().contains('1'));
    let start = Instant::now();
    assert!(
        run(
            Command::new("/bin/sleep").arg("10"),
            &control,
            Duration::from_millis(20)
        )
        .is_err()
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    control.cancel();
    assert!(
        run(
            &mut Command::new("/usr/bin/true"),
            &control,
            Duration::from_secs(2)
        )
        .is_err()
    );
}
