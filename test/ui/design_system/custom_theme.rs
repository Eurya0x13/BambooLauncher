use super::*;

#[test]
fn resolves_both_palettes_and_keeps_missing_builtin_roles() {
    let definition = ThemeDefinition::from_lua(include_bytes!(
        "../../../ui/examples/lua/moonlight-theme.lua"
    ))
    .unwrap();
    let theme = definition.resolve().unwrap();
    assert_eq!(theme.name, "Moonlight");
    assert_eq!(theme.colors(Appearance::Dark).accent, rgb(0xB0C9F5).into());
    assert_eq!(
        theme.colors(Appearance::Dark).on_selected,
        rgb(0xD8E6FE).into()
    );
    assert_eq!(theme.colors(Appearance::Light).accent, rgb(0x344E90).into());
    assert_eq!(
        theme.colors(Appearance::Light).warning,
        Appearance::Light.default_palette().warning
    );

    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("custom-theme.json");
    assert!(CustomTheme::load(&path).unwrap().is_none());
    std::fs::write(&path, serde_json::to_vec(&definition).unwrap()).unwrap();
    let cached = CustomTheme::load(&path).unwrap().unwrap();
    assert_eq!(cached.colors(Appearance::Dark).accent, theme.dark.accent);
    assert_eq!(cached.colors(Appearance::Light).accent, theme.light.accent);
}

#[test]
fn rejects_incorrect_roles_and_colors_before_installation() {
    for source in [
        r##"return {name = "Example", dark = { accented = "#000000" }}"##,
        r##"return {name = "Example", dark = { text = "#00000055" }}"##,
        r##"return {name = "Example", dark = { scrim = "#000000" }}"##,
        r##"return {name = "Example", dark = { text = "#+00000" }}"##,
    ] {
        assert!(
            ThemeDefinition::from_lua(source.as_bytes())
                .unwrap()
                .resolve()
                .is_err()
        );
    }
}

#[test]
fn bounds_theme_execution_and_uses_a_data_only_environment() {
    assert!(ThemeDefinition::from_lua(b"return loadfile('another.lua')()").is_err());
    assert!(ThemeDefinition::from_lua(b"while true do end").is_err());
    let source = br##"
        local accent = "#ADC5FF"
        return {name = "Local colors", dark = {accent = accent}}
    "##;
    assert!(ThemeDefinition::from_lua(source).unwrap().resolve().is_ok());
}
