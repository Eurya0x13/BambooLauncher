use super::*;

#[test]
fn late_results_cannot_replace_a_new_inspection_or_repair() {
    let current = uuid::Uuid::new_v4();
    let previous = uuid::Uuid::new_v4();
    for repair in [false, true] {
        let summary = Summary {
            run: current,
            ..Default::default()
        };
        let mut state = State::Running(repair, Box::new(summary));
        assert!(state.pending(previous).is_none());
        assert!(state.pending(current).is_some());
    }
    let mut ready = State::Ready(Box::default());
    assert!(ready.pending(current).is_none());
}

#[test]
fn independent_results_stay_in_their_slots_and_do_not_enable_file_repair() {
    let mut summary = Summary::default();
    summary.record(Slot::History, (StatusTone::Success, "history".into()));
    summary.record(Slot::Mods, (StatusTone::Danger, "mods".into()));
    assert!(!summary.repairable());
    let state = State::Running(false, Box::new(summary));
    assert_eq!(state.row(Slot::History as usize).1, "history");
    assert_eq!(state.row(Slot::Mods as usize).1, "mods");
    assert!(matches!(
        state.row(Slot::Java as usize).0,
        StatusTone::Active
    ));
    assert!(matches!(
        state.row(Slot::Assets as usize).0,
        StatusTone::Active
    ));
    assert!(matches!(
        state.row(Slot::Graphics as usize).0,
        StatusTone::Neutral
    ));
}

#[test]
fn graphics_has_a_completed_marker_and_a_late_asset_error_is_repairable() {
    let graphics = Ok(health::Graphics {
        route: "OpenGL".into(),
        details: vec![],
        warning: false,
    });
    let (slot, row) = check_row(health::Check::Graphics(&graphics));
    let mut summary = Summary::default();
    summary.record(slot, row);
    summary.record(Slot::Assets, (StatusTone::Danger, "assets".into()));
    assert!(summary.repairable());
    let state = State::Running(false, Box::new(summary));
    let (tone, text) = state.row(Slot::Graphics as usize);
    assert!(matches!(tone, StatusTone::Success));
    assert_eq!(text.lines().next(), Some("OpenGL"));
}
