use super::*;

#[test]
fn active_work_vetoes_automatic_exit() {
    assert_eq!(exit_blocker(false, false, false, false, false, false), None);

    for (i, block) in [
        Block::Room,
        Block::Download,
        Block::OtherGame,
        Block::Maintenance,
        Block::Safe,
        Block::Backup,
    ]
    .into_iter()
    .enumerate()
    {
        let mut flags = [false; 6];
        flags[i] = true;
        let [r, d, o, m, s, b] = flags;
        assert_eq!(exit_blocker(r, d, o, m, s, b), Some(block));
    }

    assert_eq!(
        exit_blocker(true, true, true, true, true, true),
        Some(Block::Room)
    );
}
