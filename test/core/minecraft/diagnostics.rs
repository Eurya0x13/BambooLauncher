use super::*;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn jar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, data) in entries {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn failure_evidence_is_specific_and_bounded() {
    for (msg, cause) in [
        ("java.lang.OutOfMemoryError: Java heap space", Cause::Heap),
        (
            "java.lang.OutOfMemoryError: Direct buffer memory",
            Cause::NativeMemory,
        ),
        ("UnsupportedClassVersionError: Mod", Cause::JavaVersion),
        ("Unrecognized VM option 'Foo'", Cause::JavaOption),
        ("Incompatible mods found!", Cause::Mods),
        ("MixinApplyError: example", Cause::Mixin),
        ("VK_ERROR_DEVICE_LOST", Cause::Graphics),
        ("UnsatisfiedLinkError: test.so", Cause::NativeLibrary),
    ] {
        let result = diagnose([("crash", msg), ("log", "MixinTransformerError")]).unwrap();
        assert_eq!(result.cause, cause);
        assert_eq!(result.source, "crash");
    }
    assert!(
        diagnose([(
            "log",
            "OpenGL 4.6\n[CHAT] Incompatible mods found!\nexit code 1"
        )])
        .is_none()
    );
}

#[test]
fn version_rules_do_not_guess_about_unknown_ranges() {
    for (version, rule, expected) in [
        ("1.20.1", ">=1.20 <1.21", Some(true)),
        ("1.20", "1.20.*", Some(true)),
        ("1.21", "[1.20,1.21)", Some(false)),
        ("1.21", "[1.21]", Some(true)),
        ("48.1.2", "[47,)", Some(true)),
        ("1.21.1+mc1.21", "~1.21", Some(true)),
        ("1.20.1-beta.1", ">=1.20", Some(true)),
        ("1.20.1", "~1.20-", Some(true)),
        ("1.20-alpha", ">=1.20-", Some(true)),
        ("1.20-alpha", ">=1.20", Some(false)),
        ("1.20.1", "<1.20.1-alpha", Some(false)),
        ("snapshot", ">=1.20", None),
        ("1.20", "[1,2),[3,4)", None),
        ("", ">=1", None),
    ] {
        assert_eq!(
            versions::matches(version, rule),
            expected,
            "{version} {rule}"
        );
    }
}

#[test]
fn nested_providers_aliases_and_disabled_files() {
    let dir = tempfile::tempdir().unwrap();
    let inner = jar(&[(
        "fabric.mod.json",
        br#"{"id":"api","version":"1.1","provides":["alias"]}"#,
    )]);
    let wrapper=jar(&[
        ("fabric.mod.json",br#"{"id":"outer","jars":[{"file":"lib.jar"}],"depends":{"alias":"*","api":[">=2","1.x"],"minecraft":"1.20.x","fabricloader":">=0.16","missing":"*"},"breaks":{"bad":"*"},"suggests":{"opt":"*"}}"#),
        ("lib.jar",&inner),
    ]);
    std::fs::write(dir.path().join("outer.jar"), wrapper).unwrap();
    std::fs::write(dir.path().join("disabled.jar.disabled"), b"no").unwrap();
    std::fs::write(
        dir.path().join("bad.jar"),
        jar(&[("fabric.mod.json", br#"{"id":"bad","version":"1"}"#)]),
    )
    .unwrap();
    let result = audit(
        dir.path(),
        crate::minecraft::Loader::Fabric,
        "1.20.1",
        Some("0.15"),
    )
    .unwrap();
    assert_eq!(result.checked, 2);
    assert_eq!(result.findings.len(), 3, "{result:?}");
    for kind in [Problem::Conflict, Problem::Missing, Problem::Version] {
        assert!(
            result
                .findings
                .iter()
                .any(|f| f.problem == kind && f.file == "outer.jar")
        );
    }
}

#[test]
fn forge_scopes_and_duplicate_ids() {
    let dir = tempfile::tempdir().unwrap();
    let data = jar(&[(
        "META-INF/mods.toml",
        br#"[[mods]]
modId="real"
version="1.0"
[[dependencies.real]]
modId="other"
mandatory=false
[[dependencies.real]]
modId="server"
mandatory=true
side="SERVER"
[[dependencies.real]]
modId="minecraft"
mandatory=true
versionRange="[1.18,1.20)"
"#,
    )]);
    for file in ["a.jar", "b.jar"] {
        std::fs::write(dir.path().join(file), &data).unwrap();
    }
    let result = audit(dir.path(), crate::minecraft::Loader::Forge, "1.19.4", None).unwrap();
    assert_eq!(result.findings.len(), 1);
    assert_eq!(result.findings[0].problem, Problem::Duplicate);
    assert_eq!(result.findings[0].file, "a.jar, b.jar");
}

#[test]
fn malformed_invalid_and_server_files_are_distinguished() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.jar"), b"oops").unwrap();
    std::fs::write(
        dir.path().join("b.jar"),
        jar(&[(
            "fabric.mod.json",
            br#"{"id":"server","environment":"server"}"#,
        )]),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("c.jar"),
        jar(&[("META-INF/mods.toml", b"")]),
    )
    .unwrap();
    std::fs::write(dir.path().join("d.jar"),jar(&[("quilt.mod.json",br#"{"quilt_loader":{"id":"example","depends":[{"id":"minecraft","versions":">=1.21"}]}}"#)])).unwrap();
    let result = audit(dir.path(), crate::minecraft::Loader::Quilt, "1.20.1", None).unwrap();
    assert_eq!(
        result
            .findings
            .iter()
            .map(|f| &f.problem)
            .collect::<Vec<_>>(),
        [
            &Problem::Unreadable,
            &Problem::ServerOnly,
            &Problem::Loader,
            &Problem::Version
        ]
    );
}

#[test]
fn quilt_all_conditions_and_loader_bundles() {
    let dir = tempfile::tempdir().unwrap();
    let inner = jar(&[(
        "fabric.mod.json",
        br#"{"id":"mixinextras","version":"0.3.5"}"#,
    )]);
    let loader = jar(&[
        (
            "quilt.mod.json",
            br#"{"quilt_loader":{"id":"quilt_loader","jars":["included.jar"]}}"#,
        ),
        ("included.jar", &inner),
    ]);
    let path = dir
        .path()
        .join("minecraft/libraries/org/quiltmc/quilt-loader/0.24.0");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("quilt-loader-0.24.0.jar"), loader).unwrap();
    let loader = crate::minecraft::Loader::Quilt;
    let m = mods::loader_metadata(dir.path(), loader, Some("0.24.0")).unwrap();
    assert!(m.aliases.contains(&("mixinextras".into(), "0.3.5".into())));
    let data = jar(&[("quilt.mod.json",br#"{"quilt_loader":{"id":"example","depends":[{"id":"minecraft","versions":{"all":[">=1.20-","<1.20.2-"]}}]}}"#)]);
    std::fs::write(dir.path().join("example.jar"), data).unwrap();
    assert!(
        audit(dir.path(), loader, "1.20.1", None)
            .unwrap()
            .findings
            .is_empty()
    );
    assert_eq!(
        audit(dir.path(), loader, "1.20.2", None).unwrap().findings[0].problem,
        Problem::Version
    );
}
