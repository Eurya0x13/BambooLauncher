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
    assert_eq!(
        light.on_selected,
        Appearance::Light.default_palette().on_selected
    );
    assert_eq!(light.accent_ink, light.text);
    assert_eq!(light.canvas, Appearance::Light.default_palette().canvas);
    assert!(commands.take_palette(Appearance::Light).is_none());

    runtime
        .run::<()>("override.lua", br##"ui.setTheme({canvas = "#121623"})"##)
        .unwrap();
    let dark = commands.take_palette(Appearance::Dark).unwrap();
    assert_eq!(dark.canvas, rgb(0x121623).into());
    assert_eq!(dark.accent, Appearance::Dark.default_palette().accent);

    runtime
        .run::<()>("restore.lua", b"ui.setTheme(nil)")
        .unwrap();
    let restored = commands.take_palette(Appearance::Dark).unwrap();
    assert_eq!(restored.canvas, Appearance::Dark.default_palette().canvas);
    assert_eq!(
        restored.on_selected,
        Appearance::Dark.default_palette().on_selected
    );
}

#[test]
fn moonlight_uses_the_runtime_theme_api_for_both_appearances() {
    let data = tempfile::tempdir().unwrap();
    let commands = Rc::new(WindowCommands::default());
    let runtime =
        LuaRuntime::with_host_modules(data.path().into(), |lua| register(lua, commands.clone()))
            .unwrap();

    let source = concat!(
        "moonlight = (function()\n",
        include_str!("../../../ui/examples/lua/moonlight-theme.lua"),
        "\nend)()\n",
        "assert(moonlight.name == 'Moonlight')\n",
        "require('bamboo.ui').setTheme(moonlight.dark)"
    );
    runtime
        .run::<()>("moonlight.lua", source.as_bytes())
        .unwrap();
    let dark = commands.take_palette(Appearance::Dark).unwrap();
    assert_eq!(dark.accent, rgb(0xB0C9F5).into());
    assert_eq!(dark.on_selected, rgb(0xD8E6FE).into());

    runtime
        .run::<()>(
            "light.lua",
            b"require('bamboo.ui').setTheme(moonlight.light)",
        )
        .unwrap();
    let light = commands.take_palette(Appearance::Light).unwrap();
    assert_eq!(light.accent, rgb(0x344E90).into());
    assert_eq!(light.warning, Appearance::Light.default_palette().warning);

    assert!(
        runtime
            .run::<()>("file.lua", b"return loadfile('another.lua')()")
            .is_err()
    );
    assert!(runtime.run::<()>("binary.lua", b"\x1bLua").is_err());
}
