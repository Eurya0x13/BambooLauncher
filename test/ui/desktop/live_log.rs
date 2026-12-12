use super::*;

#[test]
fn tails_are_bounded_and_follow_replaced_files() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let log = temp.path().join("game.log");
    let lines = (1..=50).map(|n| format!("{n}\n")).collect::<String>();
    fs::write(&log, lines)?;
    let (first, tail) = latest(&log, None);
    let tail = tail.unwrap();
    assert_eq!(tail.lines().count(), 16);
    assert_eq!(tail.lines().next(), Some("35"));
    let (second, unchanged) = latest(&log, first);
    assert!(unchanged.is_none());
    fs::write(&log, "replacement")?;
    assert_eq!(latest(&log, second).1.as_deref(), Some("replacement"));
    Ok(())
}
