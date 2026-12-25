use gpui_kit::rgb;

use super::{Appearance, LuaRuntime, Rc, WindowCommands, register};

#[test]
fn lua_can_replace_and_restore_theme_colors() {
    let data = tempfile::tempdir().unwrap();
    let commands = Rc::new(WindowCommands::default());
    let runtime =
        LuaRuntime::with_host_modules(data.path().into(), |lua| register(lua, commands.clone()))
            .unwrap();

    runtime
        .run::<()>(
            "theme.lua",
            br##"
                ui = require("bamboo.ui")
                ui.setTheme({accent = "#ADC5FF"})
                assert(not pcall(ui.setTheme, {accent = "#123"}))
                assert(not pcall(ui.setTheme, {unexpected_role = "#123456"}))
            "##,
        )
        .unwrap();
    let light = commands.take_palette(Appearance::Light).unwrap();
    assert_eq!(light.accent, rgb(0xADC5FF).into());
    assert_eq!(light.on_selected, light.accent);
    assert_eq!(light.canvas, Appearance::Light.default_palette().canvas);
    assert!(commands.take_palette(Appearance::Light).is_none());

    runtime
        .run::<()>("override.lua", br##"ui.setTheme({canvas = "#121623"})"##)
        .unwrap();
    let dark = commands.take_palette(Appearance::Dark).unwrap();
    assert_eq!(dark.canvas, rgb(0x121623).into());
    assert_eq!(dark.accent, rgb(0x8BD6B6).into());

    runtime
        .run::<()>("restore.lua", b"ui.setTheme(nil)")
        .unwrap();
    let restored = commands.take_palette(Appearance::Dark).unwrap();
    assert_eq!(restored.canvas, rgb(0x111111).into());
    assert_eq!(restored.on_selected, rgb(0xCFE9DA).into());
}
