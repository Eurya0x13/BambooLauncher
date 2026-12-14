use super::*;

#[test]
fn launch_consumes_an_old_report_only_once() {
    let mut report = Some(State::Error("missing runtime".into()));
    assert!(discard_report(&mut report));
    assert!(report.is_none());
    assert!(!discard_report(&mut report));
}

#[test]
fn launch_does_not_cancel_a_check_or_repair() {
    for repair in [false, true] {
        let mut report = Some(State::Running(repair, Box::default()));
        assert!(!discard_report(&mut report));
        assert!(matches!(report, Some(State::Running(active, _)) if active == repair));
    }
}
