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
