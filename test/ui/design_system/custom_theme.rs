use super::*;

#[test]
fn rejects_incorrect_roles_and_colors() {
    for (role, value) in [
        ("accented", "#000000"),
        ("text", "#00000055"),
        ("scrim", "#000000"),
        ("text", "#+00000"),
    ] {
        let colors = BTreeMap::from([(role.to_owned(), value.to_owned())]);
        assert!(resolve_palette(Appearance::Dark, &colors).is_err());
    }
}

#[test]
fn legacy_selection_uses_accent_unless_an_explicit_foreground_is_set() {
    let mut colors = BTreeMap::from([
        ("accent".to_owned(), "#ADC5FF".to_owned()),
        ("surface_selected".to_owned(), "#36495E".to_owned()),
    ]);
    let legacy = resolve_palette(Appearance::Dark, &colors).unwrap();
    assert_eq!(legacy.on_selected, legacy.accent);

    colors.insert("on_selected".to_owned(), "#D8E6FE".to_owned());
    let explicit = resolve_palette(Appearance::Dark, &colors).unwrap();
    assert_eq!(explicit.on_selected, rgb(0xD8E6FE).into());
}
