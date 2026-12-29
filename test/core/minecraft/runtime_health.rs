use super::runtime_health;

#[test]
fn installed_runtime_needs_no_archive_lookup() {
    let result = runtime_health(21, Some("21.0.1".into()), || panic!("unexpected APK read"));
    assert_eq!(result.unwrap(), "Java 21.0.1");
}

#[test]
fn pending_runtime_requires_a_nonempty_archive() {
    for major in [8, 17, 21, 25] {
        assert_eq!(
            runtime_health(major, None, || Ok(Some(42))).unwrap(),
            tr_format!("内置 Java {major}，启动时解包", major = major)
        );

        for size in [None, Some(0)] {
            assert!(runtime_health(major, None, || Ok(size)).is_err());
        }
    }
}

#[test]
fn android_selection_checks_bundled_major_before_opening_assets() {
    use super::android_java_major;
    use bamboo_instance::settings::JavaChoice;

    assert_eq!(android_java_major(&JavaChoice::Auto, 9).unwrap(), 17);
    assert_eq!(android_java_major(&JavaChoice::Major(21), 17).unwrap(), 21);
    assert!(android_java_major(&JavaChoice::Major(19), 17).is_err());
    assert!(android_java_major(&JavaChoice::Major(8), 17).is_err());
    assert!(android_java_major(&JavaChoice::Auto, 26).is_err());
    assert!(android_java_major(&JavaChoice::Runtime("java".into()), 8).is_err());
}

#[test]
#[cfg(not(target_os = "android"))]
fn standalone_loader_pins_only_java_eight_profiles() {
    use super::check_loader_java;
    use bamboo_instance::Loader;

    for loader in [Loader::LiteLoader, Loader::OptiFine] {
        assert!(check_loader_java(loader, 8, 8).is_ok());
        assert!(check_loader_java(loader, 8, 17).is_err());
        assert!(check_loader_java(loader, 17, 21).is_ok());
    }

    assert!(check_loader_java(Loader::Forge, 8, 17).is_ok());
}
