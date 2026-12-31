//! Old preset exported from the factory in 67fe39fe, without any device preferences.
use bamboo_controls::touch_controls::{
    PresetKind, TouchControlsStore, layout_for_instance, load_store, preset_profile, save_store,
};

fn original() -> TouchControlsStore {
    let mut store = TouchControlsStore::default();
    let layout = &mut store.profiles[2];
    layout.widgets = serde_json::from_str(include_str!("fixtures/dpad-67fe39fe.json")).unwrap();
    layout.look.sensitivity_x = 1.65;
    layout.name = "My controller".into();
    store
}

#[test]
fn game_and_editor_upgrade_the_same_buttons_without_rewriting_on_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("touch-controls.json");
    let mut expected = original();
    save_store(&path, &expected).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let latest = preset_profile(PresetKind::ClassicDpad, true);
    assert_ne!(expected.profiles[2].widgets, latest.widgets);
    expected.profiles[2].widgets = latest.widgets;
    assert_eq!(load_store(Some(&path), "zh-CN"), expected);
    let selected = layout_for_instance(Some(&path), "zh-CN", Some("classic-dpad")).unwrap();
    assert_eq!(
        selected,
        serde_json::to_string(&expected.profiles[2]).unwrap()
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_changed_binding_position_or_copy_preserves_the_entire_layout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("touch-controls.json");
    for change in 0..3 {
        let mut store = original();
        let profile = &mut store.profiles[2];
        match change {
            0 => profile.widgets[0].binding = 65,
            1 => profile.widgets[1].x += 1.,
            _ => profile.id = "user-copy".into(),
        }
        save_store(&path, &store).unwrap();
        assert_eq!(load_store(Some(&path), "en-US"), store);
    }
}
