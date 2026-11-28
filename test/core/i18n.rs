use super::*;

#[test]
fn automatic_language_uses_the_first_supported_system_locale() {
    assert_eq!(Locale::detect(["fr-FR", "zh_Hans_CN"]), Locale::Chinese);
    assert_eq!(Locale::detect(["en-GB", "zh-CN"]), Locale::English);
    assert_eq!(Locale::detect(["C.UTF-8", "de-DE"]), Locale::English);
}

#[test]
fn preference_round_trips_with_language_tags_and_defaults_to_auto() {
    assert_eq!(
        serde_json::to_string(&LanguagePreference::English).unwrap(),
        "\"en-US\""
    );
    assert_eq!(
        serde_json::from_str::<LanguagePreference>("\"es-MX\"").unwrap(),
        LanguagePreference::Auto
    );
}

#[test]
fn mod_selection_actions_and_pack_update_warning_have_english_labels() {
    for (source, expected) in [
        ("启用", "Enable"),
        ("停用", "Disable"),
        ("更新", "Update"),
        ("移除", "Remove"),
        ("批量启用", "Enable selected"),
        ("批量停用", "Disable selected"),
        ("批量更新", "Update selected"),
        ("批量移除", "Remove selected"),
        ("仍要更新", "Update anyway"),
        ("导出整合包", "Export modpacks"),
    ] {
        assert_eq!(english_translation(source), Some(expected), "{source}");
    }
}
