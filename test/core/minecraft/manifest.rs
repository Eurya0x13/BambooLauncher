use super::*;

#[test]
fn legacy_natives_follow_host_rules_and_classifier() -> Result<()> {
    let library: Library = serde_json::from_value(serde_json::json!({
        "name": "example",
        "rules": [{"action":"allow"}, {"action":"disallow", "os":{"name":"linux"}}],
        "natives": {"windows":"natives-windows-${arch}"},
        "downloads": {
            "artifact": {"url":"example","sha1":"artifact","size":2},
            "classifiers": {
                "natives-windows-64": {"url":"example","sha1":"native","size":1}
            }
        }
    }))?;
    let mut platform = Platform {
        os: "windows",
        arch: "x86_64",
        java_arch: "amd64",
        bits: "64",
    };
    let picked = library.artifacts(&platform)?;

    assert_eq!(picked.len(), 2);
    assert_eq!(picked[1].sha1, "native");
    platform.os = "linux";
    assert!(library.artifacts(&platform)?.is_empty());
    platform.os = "android";
    let picked = library.artifacts(&platform)?;
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].sha1, "artifact");

    Ok(())
}

#[test]
fn official_ids_with_spaces_are_valid_and_paths_cannot_escape_cache() {
    assert!(safe_name("3D Shareware v1.34").is_ok());

    for path in [
        "/absolute",
        "libs/../outside",
        "libs/./jar",
        "C:/outside",
        r"libs\..\outside",
    ] {
        assert!(library_path(path).is_err(), "{path}");
    }
}
