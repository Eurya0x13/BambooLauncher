use super::*;

fn canvas() -> Canvas {
    Canvas::new(800., 360., 1.)
}

fn editor() -> Editor {
    let mut store = TouchControlsStore::default();
    store.active_mut().widgets.clear();
    Editor::new(store, "en")
}

#[test]
fn fixed_commands_only_accept_their_declared_attributes() {
    let mut model = editor();
    for target in [Target::Settings, Target::Input] {
        model.select(Some(target));
        assert!(!model.delete());
        assert!(!model.duplicate());
        assert!(!model.edit(|w| {
            w.binding = KEY_ESCAPE;
            w.id.clear();
            w.visibility = WidgetVisibility::Menu;
        }));
        assert!(!model.dirty());
    }
    assert!(model.resize(200., 70., canvas()));
    let input = model.selected_widget().unwrap();
    assert_eq!((input.width, input.height), (80., 80.));
    assert!(model.reset_fixed());
    assert!(!model.dirty());
    model.select(Some(Target::Settings));
    assert!(!model.resize(80., 70., canvas()));
    assert!(model.nudge(-1., 2., canvas()));
    let settings = model.profile().settings_button.unwrap();
    assert_eq!((settings.x, settings.y), (13., 10.));
    assert!(model.undo());
    assert!(!model.dirty());
}

#[test]
fn drag_is_transient_cancellable_and_maps_to_the_nearest_corner() {
    let mut model = editor();
    let c = Canvas::new(1200., 540., 1.5);
    let target = Target::Settings;
    let r = model.bounds(target, c).unwrap();
    assert_eq!(r.center(), (1152., 42.));
    assert!(model.begin_drag(1152., 42., c));
    assert!(!model.drag_to(1150., 41., c));
    assert!(!model.dragging());
    assert!(model.drag_to(150., 390., c));
    assert!(model.dragging());
    assert_eq!(model.bounds(target, c).unwrap().center(), (150., 390.));
    assert!(!model.dirty());
    model.end_drag(true);
    assert_eq!(model.bounds(target, c), Some(r));
    assert!(!model.can_undo());
    model.begin_drag(1152., 42., c);
    model.drag_to(150., 390., c);
    model.end_drag(false);
    let pos = model.profile().settings_button.unwrap();
    assert_eq!(pos.anchor, WidgetAnchor::BottomLeft);
    assert_eq!((pos.x, pos.y), (80., 80.));
    assert!(model.undo());
    assert_eq!(model.bounds(target, c), Some(r));
    assert!(model.redo());
    assert_eq!(model.bounds(target, c).unwrap().center(), (150., 390.));
}

#[test]
fn center_snap_guides_and_resize_handle_use_preview_geometry() {
    let mut model = editor();
    let c = canvas();
    assert_eq!(c.grid_step(), 24.);
    assert!(model.add(WidgetKind::Button));
    let t = model.selected().unwrap();
    model.begin_drag(400., 180., c);
    assert!(model.drag_to(403., 182., c));
    assert_eq!(model.guides(), (Some(400.), Some(180.)));
    assert_eq!(model.bounds(t, c).unwrap().center(), (400., 180.));
    model.end_drag(false);
    assert_eq!(model.guides(), (None, None));
    assert!(model.begin_drag(373., 153., c));
    model.drag_to(343., 143., c);
    let preview = model.bounds(t, c).unwrap();
    assert_eq!((preview.width, preview.height), (74., 74.));
    assert_eq!((preview.x, preview.y), (353., 133.));
    model.end_drag(false);
    assert_eq!(model.bounds(t, c), Some(preview));
    assert!(model.undo());
    assert_eq!(model.bounds(t, c).unwrap().width, 54.);
    assert!(model.undo());
    assert!(!model.dirty());
}

#[test]
fn canvas_changes_abort_drag_and_clipped_moves_preserve_requested_size() {
    let mut model = editor();
    model.add(WidgetKind::Joystick);
    let t = model.selected().unwrap();
    let c = Canvas::new(400., 80., 1.);
    assert!(model.begin_drag(89., 40., c));
    model.drag_to(285., 40., c);
    assert!(!model.drag_to(285., 40., canvas()));
    model.end_drag(false);
    assert_eq!(model.bounds(t, c).unwrap().x, 24.);
    model.begin_drag(89., 40., c);
    model.drag_to(285., 40., c);
    model.end_drag(false);
    assert_eq!(model.selected_widget().unwrap().height, 130.);
}

#[test]
fn slider_samples_are_one_action_and_cancel_keeps_redo() {
    let mut model = editor();
    model.add(WidgetKind::Button);
    let original = model.selected_widget().unwrap();
    model.begin_edit();
    for size in [58., 64., 72.] {
        model.resize(size, size, canvas());
    }
    model.finish_edit();
    assert!(model.undo());
    assert_eq!(model.selected_widget(), Some(original.clone()));
    model.begin_edit();
    model.edit(|w| w.opacity = 0.2);
    model.cancel_edit();
    assert_eq!(model.selected_widget(), Some(original));
    assert!(model.redo());
    assert_eq!(model.selected_widget().unwrap().width, 72.);
    let mut preview = model.preview();
    preview.edit(|w| w.opacity = 0.25);
    assert_ne!(preview.selected_widget(), model.selected_widget());
}

#[test]
fn layer_changes_and_history_keep_selection_valid() {
    let mut model = editor();
    model.set_layer(Layer::Menu);
    model.add(WidgetKind::Button);
    let button = model.selected().unwrap();
    assert_eq!(
        model.selected_widget().unwrap().visibility,
        WidgetVisibility::Menu
    );
    model.add(WidgetKind::Joystick);
    assert_eq!(model.layer(), Layer::Game);
    assert!(!model.visible().contains(&button));
    model.select(Some(button));
    assert_eq!(model.layer(), Layer::Menu);
    model.edit(|w| w.visibility = WidgetVisibility::InGame);
    assert_eq!(model.layer(), Layer::Game);
    assert!(model.undo());
    assert_eq!(model.layer(), Layer::Menu);
    assert_eq!(model.selected(), Some(button));
    assert!(model.duplicate());
    assert!(!model.can_redo());
    let id = model.selected_widget().unwrap().id;
    assert_ne!(model.widget(button).unwrap().id, id);
    assert!(model.delete());
    assert!(model.selected().is_none());
    assert!(model.undo());
    assert_eq!(model.selected_widget().unwrap().id, id);
}

#[test]
fn profile_changes_are_undoable_and_failed_import_does_not_discard_history() {
    let mut model = editor();
    assert!(!model.delete_profile());
    assert!(!model.select_profile("invalid"));
    assert!(!model.dirty());
    assert!(model.duplicate_profile());
    assert!(model.rename_profile("  Layout  "));
    assert_eq!(model.profile().name, "Layout");
    assert!(model.add(WidgetKind::Button));
    let json = model.store().export_active_json().unwrap();
    let id = model.profile().id.clone();
    model.import_profile(&json).unwrap();
    assert_ne!(model.profile().id, id);
    assert!(model.undo());
    assert!(model.import_profile("broken").is_err());
    assert!(model.can_redo());
    assert_eq!(model.profile().id, id);
    assert!(model.delete_profile());
    assert!(model.undo());
    assert_eq!(model.profile().id, id);
}

#[test]
fn preset_and_reset_do_not_replace_custom_camera_settings() {
    let mut store = TouchControlsStore::default();
    store.active_mut().look.invert_y = true;
    let mut model = Editor::new(store, "en");
    model.select(Some(Target::Settings));
    model.nudge(1., 0., canvas());
    model.load_preset(PresetKind::FourFinger);
    assert!(model.profile().look.invert_y);
    assert!(model.profile().settings_button.is_some());
    model.reset();
    assert!(model.profile().look.invert_y);
    assert!(model.profile().settings_button.is_none());
}

#[test]
fn test_mode_owns_fingers_independently_and_never_modifies_the_store() {
    let mut model = editor();
    let c = canvas();
    model.add(WidgetKind::Joystick);
    let joystick = model.selected().unwrap();
    model.add(WidgetKind::Button);
    let button = model.selected().unwrap();
    let before = model.store().clone();
    model.set_testing(true);
    model.test_down(1, 200., 100., c);
    model.test_down(2, 400., 180., c);
    model.test_down(3, 400., 180., c);
    assert_eq!(model.joystick_center(joystick), Some((200., 100.)));
    model.test_move(1, 200., 10., c);
    assert_eq!(model.joystick(joystick), Some((0., -1.)));
    assert!(model.pressed(button));
    model.test_up(3);
    assert!(model.pressed(button));
    assert!(!model.delete());
    assert!(!model.undo());
    model.set_testing(false);
    assert!(!model.pressed(button));
    assert!(model.joystick(joystick).is_none());
    assert_eq!(model.store(), &before);
}

#[test]
fn trial_joystick_uses_the_native_radius_for_travel_and_hit_testing() {
    let c = canvas();
    for (width, height, floating) in [(180., 100., false), (100., 180., true)] {
        let mut model = editor();
        model.add(WidgetKind::Joystick);
        let stick = model.selected().unwrap();
        model.edit(|w| {
            w.width = width;
            w.height = height;
            w.floating = floating;
            w.shape = WidgetShape::Rounded;
            w.hitbox_pad = 0.;
        });
        let (x, y) = model.bounds(stick, c).unwrap().center();
        let outside = if floating { (x, y + 70.) } else { (x + 70., y) };
        assert_eq!(model.hit(outside.0, outside.1, c), Some(stick));
        model.set_testing(true);
        assert_eq!(model.hit(outside.0, outside.1, c), None);
        model.test_down(1, x, y, c);
        model.test_move(1, x + 15., y - 20., c);
        assert_eq!(model.joystick(stick), Some((0.3, -0.4)));
        model.test_move(1, x + 60., y - 80., c);
        assert_eq!(model.joystick(stick), Some((0.6, -0.8)));
        model.test_up(1);
        assert_eq!(model.joystick(stick), None);
    }
}

#[test]
fn rejected_button_leaves_the_other_finger_steering_until_full_cancel() {
    let mut model = editor();
    let c = canvas();
    model.add(WidgetKind::Joystick);
    let joystick = model.selected().unwrap();
    model.add(WidgetKind::Button);
    let button = model.selected().unwrap();
    model.set_testing(true);

    model.test_down(0, 400., 180., c);
    model.test_down(1, 200., 100., c);
    assert!(model.pressed(button));
    model.test_cancel_contact(0, 2);
    assert!(!model.pressed(button));
    assert_eq!(model.joystick_center(joystick), Some((200., 100.)));
    model.test_move(1, 200., 10., c);
    assert_eq!(model.joystick(joystick), Some((0., -1.)));
    model.test_cancel_contact(1, 1);
    assert!(model.joystick(joystick).is_none());
}

#[test]
fn rejected_toggle_keeps_its_latch_and_the_other_fingers_dpad_swipe() {
    let mut model = editor();
    let c = canvas();
    model.add(WidgetKind::Dpad);
    let first = model.selected().unwrap();
    model.duplicate();
    let second = model.selected().unwrap();
    model.nudge(82., -18., c);
    model.add(WidgetKind::Button);
    let toggle = model.selected().unwrap();
    model.nudge(200., 0., c);
    model.edit(|w| w.trigger = TriggerMode::Toggle);
    let (x, y) = model.bounds(toggle, c).unwrap().center();
    model.set_testing(true);

    model.test_down(0, x, y, c);
    model.test_down(1, 400., 180., c);
    model.test_cancel_contact(0, 2);
    assert!(model.pressed(toggle));
    assert!(model.pressed(first));
    model.test_move(1, 500., 180., c);
    assert!(!model.pressed(first));
    assert!(model.pressed(second));

    // Reusing the rejected ID must be a new press and flip the latch off.
    model.test_down(0, x, y, c);
    model.test_cancel_contact(0, 2);
    assert!(!model.pressed(toggle));
    model.test_down(0, x, y, c);
    model.test_up(0);
    model.test_cancel_contact(1, 1);
    assert!(!model.pressed(toggle));
    assert!(!model.pressed(second));
}

#[test]
fn toggle_and_swipe_preview_clear_on_cancel() {
    let mut model = editor();
    let c = canvas();
    model.add(WidgetKind::Dpad);
    let first = model.selected().unwrap();
    model.duplicate();
    let second = model.selected().unwrap();
    model.nudge(82., -18., c);
    model.set_testing(true);
    model.test_down(1, 400., 180., c);
    model.test_move(1, 500., 180., c);
    assert!(!model.pressed(first));
    assert!(model.pressed(second));
    model.set_testing(false);
    model.edit(|w| w.trigger = TriggerMode::Toggle);
    model.set_testing(true);
    model.test_down(1, 500., 180., c);
    model.test_up(1);
    assert!(model.pressed(second));
    model.test_cancel();
    assert!(!model.pressed(second));
}

#[test]
fn imports_require_explicit_controls_and_never_silently_truncate() {
    let mut model = editor();
    let oversized = serde_json::json!({"widgets":vec![TouchWidget::default();MAX_WIDGETS+1]});
    for invalid in ["{}", r#"{"widgets":[]}"#, &oversized.to_string()] {
        assert!(model.import_profile(invalid).is_err());
        assert!(!model.can_undo());
        assert!(!model.dirty());
    }
    let full = serde_json::json!({"widgets":vec![TouchWidget::default();MAX_WIDGETS]});
    model.import_profile(&full.to_string()).unwrap();
    assert_eq!(model.profile().widgets.len(), MAX_WIDGETS);
    assert!(!model.add(WidgetKind::Button));
    assert!(model.undo());
    assert!(!model.dirty());
}

#[test]
fn loading_a_template_keeps_a_copy_custom_and_deletable() {
    let mut model = editor();
    assert!(model.duplicate_profile());
    let id = model.profile().id.clone();
    assert!(model.load_preset(PresetKind::FourFinger));
    assert_eq!(model.profile().id, id);
    assert_eq!(model.profile().preset, PresetKind::Custom);
    assert!(model.store().can_delete_active());
    assert!(model.undo());
    assert_eq!(model.profile().id, id);
}
