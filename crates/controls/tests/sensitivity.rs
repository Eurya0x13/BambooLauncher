use bamboo_controls::touch_controls::{
    SensitivityAxis::{Horizontal, Vertical},
    TouchControlsStore, load_editor_store, load_store, save_sensitivity, save_store,
    save_store_if_unchanged,
};
use serde_json::{Value, json};
use std::fs;

#[test]
fn bound_profile_patches_only_one_axis_and_preserves_extensions_and_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.json");
    let mut raw = serde_json::to_value(TouchControlsStore::default()).unwrap();
    raw["extension"] = json!({"theme":"tester"});
    let entry = &mut raw["profiles"][2];
    entry["widgets"] = serde_json::from_str(include_str!("fixtures/dpad-67fe39fe.json")).unwrap();
    entry["future"] = json!(true);
    entry["look"]["custom"] = json!([0, 1]);
    fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    let live = load_store(Some(&path), "en-US").profiles.remove(2);
    assert_ne!(
        raw["profiles"][2]["widgets"],
        serde_json::to_value(&live.widgets).unwrap()
    );
    let after = save_sensitivity(&path, "en-US", &live, Horizontal, 165).unwrap();
    assert_eq!(after.widgets, live.widgets);
    assert_eq!(after.look.sensitivity_x, 1.65);
    raw["profiles"][2]["look"]["sensitivity_x"] = json!(1.65);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        raw
    );
}

#[test]
fn missing_store_uses_defaults_without_selecting_an_instance_or_reviving_deleted_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.json");
    let store = TouchControlsStore::default_for_language("en-US");
    let mut live = store.profiles[1].clone();
    save_sensitivity(&path, "en-US", &live, Vertical, 20).unwrap();
    let loaded = load_store(Some(&path), "en-US");
    assert_eq!(loaded.active_profile_id, store.active_profile_id);
    assert_eq!(loaded.profiles[1].look.sensitivity_y, 0.2);
    let before = fs::read(&path).unwrap();
    live.id = "deleted".into();
    assert!(save_sensitivity(&path, "en-US", &live, Vertical, 300).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn invalid_data_cannot_be_replaced_by_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.json");
    let store = TouchControlsStore::default();
    let mut duplicate = store.clone();
    duplicate.profiles.push(store.active().clone());
    let mut wrong_version = store.clone();
    wrong_version.version += 1;
    for bad in [
        b"{".to_vec(),
        b"{}".to_vec(),
        b"null".to_vec(),
        vec![0xff; 600_000],
        serde_json::to_vec(&duplicate).unwrap(),
        serde_json::to_vec(&wrong_version).unwrap(),
    ] {
        fs::write(&path, &bad).unwrap();
        assert!(load_editor_store(&path, "zh-CN").is_err());
        assert!(save_store_if_unchanged(&path, &store, Some(&bad)).is_err());
        assert!(save_sensitivity(&path, "zh-CN", store.active(), Horizontal, 125).is_err());
        assert_eq!(fs::read(&path).unwrap(), bad);
    }
}

#[test]
fn editor_uses_the_opened_bytes_and_keeps_undo_history_when_saving_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.json");
    let (initial, original) = load_editor_store(&path, "en-US").unwrap();
    assert!(original.is_none() && !path.exists());
    save_store_if_unchanged(&path, &initial, None).unwrap();

    let (store, original) = load_editor_store(&path, "en-US").unwrap();
    assert_eq!(original.as_ref().unwrap(), &fs::read(&path).unwrap());
    let mut editor = bamboo_controls::editor::Editor::new(store, "en-US");
    assert!(editor.rename_profile("draft"));
    let lock = fs::File::open(path.with_added_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(save_store_if_unchanged(&path, editor.store(), original.as_deref()).is_err());
    assert_eq!(fs::read(&path).unwrap(), *original.as_ref().unwrap());
    assert!(editor.undo() && !editor.dirty());
    assert!(editor.redo() && editor.dirty());
    drop(lock);
    save_store_if_unchanged(&path, editor.store(), original.as_deref()).unwrap();
    assert_eq!(load_store(Some(&path), "en-US").active().name, "draft");
}

#[test]
fn stale_writers_preserve_newer_axes_and_do_not_mutate_the_live_snapshot_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.json");
    let store = TouchControlsStore::default();
    save_store(&path, &store).unwrap();
    let original = fs::read(&path).unwrap();
    let live = store.active();
    save_sensitivity(&path, "en", live, Horizontal, 120).unwrap();
    save_sensitivity(&path, "en", live, Vertical, 130).unwrap();
    let before = fs::read(&path).unwrap();
    assert!(save_sensitivity(&path, "en", live, Horizontal, 140).is_err());
    assert!(save_store_if_unchanged(&path, &store, Some(&original)).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(live.look.sensitivity_x, 1.);
    let updated = load_store(Some(&path), "en");
    assert_eq!(updated.active().look.sensitivity_x, 1.2);
    assert_eq!(updated.active().look.sensitivity_y, 1.3);
}

#[test]
fn exclusive_save_does_not_wait_on_another_process_or_create_a_partial_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.json");
    let store = TouchControlsStore::default();
    let lock = fs::File::create(path.with_added_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(save_sensitivity(&path, "en", store.active(), Horizontal, 120).is_err());
    assert!(save_store(&path, &store).is_err());
    assert!(!path.exists());
    drop(lock);
    for percent in [0, 19, 301] {
        assert!(save_sensitivity(&path, "en", store.active(), Vertical, percent).is_err());
    }
    assert!(!path.exists());
}
