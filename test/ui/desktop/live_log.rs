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

#[test]
fn live_tail_counts_messages_instead_of_xml_lines() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("latest-launch.log");
    let events = (1..=20)
        .map(|i| {
            format!(
                "<log4j:Event thread='main' level='INFO'>\n  \
                    <log4j:Message><![CDATA[entry {i}]]></log4j:Message>\n</log4j:Event>\n"
            )
        })
        .collect::<String>();

    fs::write(&path, events)?;
    let text = latest(&path, None).1.unwrap();
    assert_eq!(text.lines().count(), 16);
    assert_eq!(text.lines().next(), Some("[main/INFO] entry 5"));
    assert!(text.ends_with("[main/INFO] entry 20"));

    Ok(())
}
