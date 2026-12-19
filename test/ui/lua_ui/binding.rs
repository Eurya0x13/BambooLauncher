use std::cell::Cell;

use super::*;

struct NativeProgress(Rc<Cell<Option<f64>>>);

impl UserData for NativeProgress {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("get", |_, binding, ()| Ok(binding.0.get()));
    }
}

#[test]
fn reads_native_progress_and_only_reports_changes() {
    let lua = Lua::new();
    let fraction = Rc::new(Cell::new(None));
    let native = lua
        .create_userdata(NativeProgress(fraction.clone()))
        .unwrap();
    let mut binding = Binding::new(&lua, Value::UserData(native), Scalar::fraction).unwrap();

    assert!(binding.needs_polling());
    assert_eq!(binding.value, None);
    assert!(!binding.refresh().unwrap());

    fraction.set(Some(0.5));
    assert!(binding.refresh().unwrap());
    assert_eq!(binding.value, Some(0.5));
    assert!(!binding.refresh().unwrap());

    fraction.set(Some(1.));
    assert!(binding.refresh().unwrap());
    assert_eq!(binding.value, Some(1.));
}

#[test]
fn reads_local_state_written_from_lua() {
    let lua = Lua::new();
    let state = lua
        .create_userdata(State::new(Scalar::Text("A".into())))
        .unwrap();
    lua.globals().set("state", state.clone()).unwrap();
    let mut binding = Binding::new(&lua, Value::UserData(state), Scalar::text).unwrap();
    assert!(!binding.needs_polling());
    assert_eq!(binding.value, "A");

    lua.load("state:set('B')").exec().unwrap();
    assert!(binding.refresh().unwrap());
    assert_eq!(binding.value, "B");

    lua.load("state:set(false)").exec().unwrap();
    assert!(binding.refresh().is_err());
    assert_eq!(binding.value, "B");
}
