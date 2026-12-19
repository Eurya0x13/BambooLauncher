use super::*;
use std::process::{Command, Stdio};

#[test]
fn detects_a_process_running_in_the_game_directory() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("instance");
    let game = directory.join("game");

    std::fs::create_dir_all(&game)?;
    let mut child = Command::new("sh")
        .args(["-c", "read line"])
        .current_dir(&game)
        .stdin(Stdio::piped())
        .spawn()?;

    let active = check_game_processes(&directory);
    drop(child.stdin.take());
    child.wait()?;
    assert!(active.is_err(), "a running game process must be detected");
    check_game_processes(&directory)?;

    Ok(())
}

#[test]
fn game_child_keeps_the_directory_locked_after_the_launcher_releases_it() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("instance");
    let held = lock(&directory)?;
    let mut command = Command::new("sh");

    command.args(["-c", "read line"]).stdin(Stdio::piped());
    inherit(&mut command, &held);
    let mut child = command.spawn()?;

    drop(held);
    let blocked = lock(&directory).is_err();
    drop(child.stdin.take());
    child.wait()?;
    assert!(blocked);
    assert!(lock(&directory).is_ok());

    Ok(())
}

#[test]
fn short_lived_inherited_lock_is_released_before_retry_deadline() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("instance");
    let held = lock(&directory)?;
    let mut command = Command::new("sh");

    command.args(["-c", "sleep 0.08"]).stdin(Stdio::null());
    inherit(&mut command, &held);
    let mut child = command.spawn()?;
    drop(held);

    let acquired = lock(&directory);
    child.wait()?;
    assert!(acquired.is_ok(), "short-lived inherited lock did not clear");

    Ok(())
}
