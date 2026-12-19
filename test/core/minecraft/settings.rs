use super::*;

#[test]
fn missing_game_language_preference_defaults_to_sync_and_explicit_opt_out_is_preserved()
-> Result<()> {
    let settings: GlobalSettings = serde_json::from_str(r#"{"check_integrity":false}"#)?;
    assert_eq!(settings.language, crate::i18n::LanguagePreference::Auto);
    assert!(settings.sync_game_language);
    assert!(!settings.check_integrity);
    let opted_out: GlobalSettings = serde_json::from_str(r#"{"sync_game_language":false}"#)?;
    assert!(!opted_out.sync_game_language);

    Ok(())
}

#[test]
fn instance_inherits_each_setting_independently() {
    let global = GameOptions {
        jvm_args: "-Dglobal=true".into(),
        priority: Priority::BelowNormal,
        java: JavaChoice::Major(21),
        ..GameOptions::default()
    };
    let local = InstanceOptions {
        java: Some(JavaChoice::Auto),
        jvm_args: Some(String::new()),
        ..Default::default()
    };
    let applied = local.resolve(&global);

    assert_eq!(applied.java, JavaChoice::Auto);
    assert!(applied.jvm_args.is_empty());
    assert_eq!(applied.priority, Priority::BelowNormal);
}

#[test]
fn android_graphics_choices_preserve_inheritance_default_and_explicit_selection() -> Result<()> {
    let legacy: GameOptions = serde_json::from_str(r#"{"opengl":"system","vulkan":"system"}"#)?;
    assert_eq!(legacy.opengl, OpenGlRenderer::System);
    assert_eq!(legacy.vulkan, VulkanDriver::System);

    let mut global = legacy;
    global.opengl = OpenGlRenderer::MobileGl;
    global.vulkan = VulkanDriver::AndroidSystem;
    let global: GameOptions = serde_json::from_str(&serde_json::to_string(&global)?)?;

    let inherited = InstanceOptions::default().resolve(&global);
    assert_eq!(inherited.opengl, OpenGlRenderer::MobileGl);
    assert_eq!(inherited.vulkan, VulkanDriver::AndroidSystem);

    let overrides = InstanceOptions {
        opengl: Some(OpenGlRenderer::System),
        vulkan: Some(VulkanDriver::System),
        ..InstanceOptions::default()
    };
    let overrides: InstanceOptions = serde_json::from_str(&serde_json::to_string(&overrides)?)?;
    let resolved = overrides.resolve(&global);

    assert_eq!(resolved.opengl, OpenGlRenderer::System);
    assert_eq!(resolved.vulkan, VulkanDriver::System);
    let mesa: InstanceOptions = serde_json::from_str(r#"{"vulkan":"android_mesa"}"#)?;
    assert_eq!(mesa.resolve(&global).vulkan, VulkanDriver::AndroidMesa);
    assert_eq!(
        serde_json::to_string(&mesa)?,
        r#"{"vulkan":"android_mesa"}"#
    );

    Ok(())
}

#[test]
fn manual_memory_is_bounded_by_host_and_quoting_is_preserved() {
    let host = MemoryInfo {
        total_mib: 8192,
        available_mib: 4096,
    };
    let manual = MemorySetting {
        mode: MemoryMode::Manual,
        limit_mib: 16384,
    };
    assert_eq!(MemoryInfo::allocation(Some(host), manual, false), 8192);
    assert_eq!(
        jvm_arguments(r#"-ea "-Dname=a b""#).unwrap(),
        ["-ea", "-Dname=a b"]
    );
    assert!(jvm_arguments(r#""-ea"#).is_err());
}

#[test]
fn game_scale_never_changes_launcher_scale_and_defaults_to_native() -> Result<()> {
    let global = GameOptions::default();
    let mut local: InstanceOptions = serde_json::from_str("{}")?;
    assert_eq!(local.resolve(&global).render_percent, None);

    for percent in [0, 1, 49, 101, 255] {
        local.render_percent = Some(percent);
        assert_eq!(local.resolve(&global).render_percent, None);
    }

    local.render_percent = Some(80);
    local.touch_profile = Some("two-finger".into());
    let saved: InstanceOptions = serde_json::from_slice(&serde_json::to_vec(&local)?)?;
    assert_eq!(saved.resolve(&global).render_percent, Some(80));
    assert_eq!(
        saved.resolve(&global).touch_profile.as_deref(),
        Some("two-finger")
    );
    assert_eq!(global, GameOptions::default());

    Ok(())
}
