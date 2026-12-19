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
