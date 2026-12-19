use super::*;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;

#[test]
fn stop_requests_are_bound_to_a_live_child_and_cannot_be_reused() -> io::Result<()> {
    let control = LaunchControl::default();
    let other = LaunchControl::default();
    assert!(!control.stop_game(Stop::Force));
    let mut child = Command::new("sleep").arg("5").spawn()?;
    let worker = &control.0.process;
    let _attached = worker.attach(child.id());

    assert_eq!(control.process_id(), Some(child.id()));
    assert!(!other.stop_game(Stop::Force));
    assert!(control.stop_game(Stop::Request));
    assert!(!control.stop_game(Stop::Request));
    let status = worker.wait(&mut child, &|_| {})?;
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert_eq!(control.stop_sent(), Some(Stop::Request));
    assert_eq!(control.process_id(), None);
    assert!(!control.stop_game(Stop::Force));

    Ok(())
}

#[test]
fn force_supersedes_a_queued_polite_request() -> io::Result<()> {
    let control = LaunchControl::default();
    let mut child = Command::new("sleep").arg("5").spawn()?;
    let worker = &control.0.process;
    let _attached = worker.attach(child.id());

    assert!(control.stop_game(Stop::Request));
    assert!(control.stop_game(Stop::Force));
    assert!(!control.stop_game(Stop::Request));
    assert_eq!(
        worker.wait(&mut child, &|_| {})?.signal(),
        Some(libc::SIGKILL)
    );
    assert_eq!(control.stop_sent(), Some(Stop::Force));

    Ok(())
}
