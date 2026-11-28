use super::*;
use std::process::{Command, Stdio};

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
