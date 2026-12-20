use super::*;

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

#[test]
fn linked_catalog_preserves_formatting_and_language_switches() {
    use crate::{i18n::Locale, tr, tr_format};

    let original = Locale::current();
    Locale::English.set_current();
    assert_eq!(tr!("启用"), "Enable");
    assert_eq!(tr_format!("已接收 {:.2} MiB", 1.5), "Received 1.50 MiB");
    assert_eq!(
        tr_format!("已接收 {transferred:.1} MiB", transferred = 1.25),
        "Received 1.2 MiB"
    );
    assert_eq!(
        tr_format!("从{target}移除「{}」？", "item", target = "folder"),
        "Remove “item” from folder?"
    );
    assert_eq!(
        tr_format!("更新「{}」中的 {} 个模组？", "demo", 3),
        "Update the selected mods in “demo” (3)?"
    );

    Locale::Chinese.set_current();
    assert_eq!(tr!("启用"), "启用");
    assert_eq!(tr_format!("已接收 {:.2} MiB", 1.5), "已接收 1.50 MiB");
    original.set_current();
}
