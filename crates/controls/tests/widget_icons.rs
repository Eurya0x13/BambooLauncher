use bamboo_controls::{
    editor::{Editor, Target},
    touch_controls::{
        TouchControlsStore, TouchWidget, WidgetIcon, WidgetKind, layout_for_instance, save_store,
    },
};
use serde_json::json;

#[test]
fn old_widgets_and_unknown_icons_keep_their_text_and_original_shape() {
    let old = json!({"label":"Jump","binding":32,"trigger":"hold"});
    let widget: TouchWidget = serde_json::from_value(old.clone()).unwrap();
    assert!(widget.icon.is_none());
    assert!(serde_json::to_value(&widget).unwrap().get("icon").is_none());
    for icon in [
        json!("unknown"),
        json!("../arbitrary.svg"),
        json!("https://example.invalid/icon.svg"),
        json!({"jump":null}),
        json!(123),
        json!(null),
    ] {
        let mut imported = old.clone();
        imported["icon"] = icon;
        let decoded: TouchWidget = serde_json::from_value(imported).unwrap();
        assert_eq!(decoded, widget);
    }
}

#[test]
fn choosing_an_icon_is_reversible_and_never_changes_the_action_or_label() {
    let mut model = Editor::new(TouchControlsStore::default(), "en");
    for kind in [WidgetKind::Button, WidgetKind::Dpad] {
        assert!(model.add(kind));
        let original = model.selected_widget().unwrap();
        let mut expected = original.clone();
        expected.icon = Some(WidgetIcon::Jump);
        assert!(model.edit(|w| w.icon = expected.icon));
        assert!(!model.edit(|w| w.icon = expected.icon));
        assert_eq!(model.selected_widget().unwrap(), expected);
        assert!(model.undo());
        assert_eq!(model.selected_widget().unwrap(), original);
        assert!(model.redo());
        assert!(model.duplicate());
        let copy = model.selected_widget().unwrap();
        assert_ne!(copy.id, original.id);
        assert_eq!(copy.icon, expected.icon);
        assert_eq!(copy.label, original.label);
        assert!(model.edit(|w| w.icon = None));
        assert_eq!(model.selected_widget().unwrap().label, original.label);
    }
    for host in [Target::Input, Target::Settings] {
        model.select(Some(host));
        assert!(!model.edit(|w| w.icon = Some(WidgetIcon::Jump)));
    }
    assert!(model.add(WidgetKind::Joystick));
    assert!(!model.edit(|w| w.icon = Some(WidgetIcon::Jump)));
}

#[test]
fn profile_transfer_and_game_launch_keep_the_same_icon_identifier() {
    let mut editor = Editor::new(TouchControlsStore::default(), "en");
    assert!(editor.add(WidgetKind::Button));
    assert!(editor.edit(|w| w.icon = Some(WidgetIcon::Bow)));
    let text = editor.store().export_active_json().unwrap();
    let mut receiver = Editor::new(TouchControlsStore::default(), "zh-CN");
    receiver.import_profile(&text).unwrap();
    assert_eq!(receiver.profile().widgets, editor.profile().widgets);

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("touch-controls.json");
    save_store(&path, receiver.store()).unwrap();
    let launch = layout_for_instance(Some(&path), "en", Some(&receiver.profile().id)).unwrap();
    let json: serde_json::Value = serde_json::from_str(&launch).unwrap();
    let button = json["widgets"].as_array().unwrap().last().unwrap();
    assert_eq!(button["icon"], "bow");
    assert_eq!(button["label"], "C");
}
