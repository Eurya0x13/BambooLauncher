use super::*;
#[path = "jar.rs"]
mod fixture;
use fixture::jar;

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
fn failure_evidence_keeps_source_order_and_latest_line_within_each_priority() {
    let first = "Incompatible mods found!\nMixinApplyError\nFound duplicate mods";
    let second = "UnsatisfiedLinkError: test.so\nVK_ERROR_DEVICE_LOST";
    let third = "UnsupportedClassVersionError";
    let mods = diagnose([("first", first), ("third", "Incompatible mods found!")]).unwrap();
    assert_eq!(mods.cause, Cause::Mods);
    assert_eq!(mods.source, "first");
    assert_eq!(mods.evidence, "Found duplicate mods");

    let vm = diagnose([("first", first), ("second", second), ("third", third)]).unwrap();
    assert_eq!(vm.cause, Cause::Graphics);
    assert_eq!(vm.source, "second");
    assert_eq!(vm.evidence, "VK_ERROR_DEVICE_LOST");

    let mixed = diagnose([("single", "VK_ERROR_DEVICE_LOST MissingModsException:")]).unwrap();
    assert_eq!(mixed.cause, Cause::Mods);
}

#[test]
fn failure_evidence_skips_oversized_lines_and_truncates_at_character_boundaries() {
    let long = format!("OutOfMemoryError: Java heap space {}", "x".repeat(8192));
    let evidence = format!("MixinApplyError {}", "图".repeat(500));
    let text = format!("  {evidence}  \n{long}\n[CHAT] VK_ERROR_DEVICE_LOST");
    let result = diagnose([("log", text.as_str())]).unwrap();

    assert_eq!(result.cause, Cause::Mixin);
    assert_eq!(
        result.evidence,
        evidence.chars().take(320).collect::<String>()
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
        ("1", "1.0.*", Some(false)),
        ("1", "~1.0", Some(true)),
        ("1.2.1+build", "1.2.*", Some(true)),
        ("1.2.1-beta.3", "^1.2.1-beta.2", Some(true)),
        ("1.2.3.4.5.6.7.8", ">=1.2", Some(true)),
        ("1.2.3.4.5.6.7.8.9", ">=1", None),
        ("1.2", ">99 <snapshot", None),
        ("snapshot", "snapshot", Some(true)),
        ("snapshot", "~snapshot", None),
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
    let wrapper = jar(&[
        (
            "fabric.mod.json",
            concat!(
                r#"{"id":"outer","jars":[{"file":"lib.jar"}],"#,
                r#""depends":{"alias":"*","api":[">=2","1.x"],"#,
                r#""minecraft":"1.20.x","fabricloader":">=0.16","missing":"*"},"#,
                r#""breaks":{"bad":"*"},"suggests":{"opt":"*"}}"#,
            )
            .as_bytes(),
        ),
        ("lib.jar", &inner),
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
        bamboo_instance::Loader::Fabric,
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

    let result = audit(dir.path(), bamboo_instance::Loader::Forge, "1.19.4", None).unwrap();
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
    std::fs::write(
        dir.path().join("d.jar"),
        jar(&[(
            "quilt.mod.json",
            concat!(
                r#"{"quilt_loader":{"id":"example","depends":[{"id":"minecraft","#,
                r#""versions":">=1.21"}]}}"#,
            )
            .as_bytes(),
        )]),
    )
    .unwrap();
    let result = audit(dir.path(), bamboo_instance::Loader::Quilt, "1.20.1", None).unwrap();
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
    let loader = bamboo_instance::Loader::Quilt;
    let m = mods::loader_metadata(dir.path(), loader, Some("0.24.0")).unwrap();
    assert!(m.aliases.contains(&("mixinextras".into(), "0.3.5".into())));
    let data = jar(&[(
        "quilt.mod.json",
        concat!(
            r#"{"quilt_loader":{"id":"example","depends":[{"id":"minecraft","#,
            r#""versions":{"all":[">=1.20-","<1.20.2-"]}}]}}"#,
        )
        .as_bytes(),
    )]);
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

#[test]
fn repair_preview_checks_actual_providers_and_new_conflicts() -> anyhow::Result<()> {
    use bamboo_instance::Loader::Fabric;
    let dir = tempfile::tempdir()?;
    let stage = tempfile::tempdir()?;
    let write = |path: &std::path::Path, json: &str| {
        std::fs::write(path, jar(&[("fabric.mod.json", json.as_bytes())]))
    };

    write(
        &dir.path().join("consumer.jar"),
        r#"{"id":"consumer","version":"1","depends":{"lib":">=2"}}"#,
    )?;
    let find = || {
        audit(dir.path(), Fabric, "1.21.4", None)
            .unwrap()
            .findings
            .remove(0)
            .repair
            .unwrap()
    };
    let missing = find();
    let verify = |target: &RepairTarget| {
        verify_repair(
            dir.path(),
            Fabric,
            "1.21.4",
            None,
            target,
            stage.path(),
            &["candidate.jar".into()],
        )
    };
    let file = stage.path().join("candidate.jar");

    for json in [
        r#"{"id":"wrong","version":"2"}"#,
        r#"{"id":"lib","version":"1"}"#,
        r#"{"id":"lib","version":"2","depends":{"missing":"*"}}"#,
        r#"{"id":"lib","version":"2","breaks":{"consumer":"*"}}"#,
    ] {
        write(&file, json)?;
        assert!(verify(&missing).is_err());
    }

    write(&file, r#"{"id":"lib","version":"2"}"#)?;
    verify(&missing)?;
    assert!(!dir.path().join("candidate.jar").exists());
    write(&dir.path().join("old.jar"), r#"{"id":"lib","version":"1"}"#)?;
    assert!(verify(&missing).is_err());
    let replace = find();
    assert_eq!(replace.replace.as_deref(), Some("old.jar"));
    verify(&replace)?;
    write(&file, r#"{"id":"other","version":"2","provides":["lib"]}"#)?;
    assert!(verify(&replace).is_err());

    Ok(())
}

#[test]
fn repair_of_wrong_game_targets_requester_and_preserves_its_id() -> anyhow::Result<()> {
    use bamboo_instance::Loader::Fabric;
    let dir = tempfile::tempdir()?;
    let stage = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("wrong.jar"),
        jar(&[(
            "fabric.mod.json",
            br#"{"id":"demo","version":"1","depends":{"minecraft":"1.19.x"}}"#,
        )]),
    )?;
    let target = audit(dir.path(), Fabric, "1.21.4", None)?
        .findings
        .remove(0)
        .repair
        .unwrap();
    assert_eq!(target.replace.as_deref(), Some("wrong.jar"));

    for (id, ok) in [("unrelated", false), ("demo", true)] {
        let metadata =
            format!(r#"{{"id":"{id}","version":"2","depends":{{"minecraft":"1.21.x"}}}}"#);
        std::fs::write(
            stage.path().join("new.jar"),
            jar(&[("fabric.mod.json", metadata.as_bytes())]),
        )?;
        assert_eq!(
            verify_repair(
                dir.path(),
                Fabric,
                "1.21.4",
                None,
                &target,
                stage.path(),
                &["new.jar".into()]
            )
            .is_ok(),
            ok
        );
    }

    Ok(())
}

#[test]
fn diagnostic_bundle_only_writes_the_selected_redacted_preview() -> anyhow::Result<()> {
    use bundle::{Part, Section};
    use std::io::Read;
    let tmp = tempfile::tempdir()?;
    let sections = [
        Section::redact(
            Part::Game,
            concat!(
                "java.lang.OutOfMemoryError: Java heap space\n",
                "Authorization: Bearer do-not-send\n--accessToken do-not-send\n",
                "[CHAT] do-not-send\nuser@private.org\n",
                "C:\\Users\\First Last\\game.jar\n/home/First Last/.minecraft\n",
                "session 99fb86d0-11ef-4314-9bee-593928ab3799\n",
                "12345678123456781234567812345678 192.168.1.9:35565\n",
                "https://private.org/abc\nmyPlayer joined\n"
            ),
            &["MYPLAYER".to_owned()],
        ),
        Section::redact(Part::Crash, "not included", &[]),
    ];
    let text = sections[0].text();

    assert!(text.contains("Java heap space"));

    for secret in [
        "do-not-send",
        "First",
        "Last",
        "private",
        "myPlayer",
        "99fb86d0",
        "12345678",
        "192.168",
    ] {
        assert!(!text.contains(secret), "{text}");
    }

    assert!(bundle::export(tmp.path(), &sections, &[]).is_err());
    let path = bundle::export(tmp.path(), &sections, &[Part::Game])?;
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    assert_eq!(archive.len(), 1);
    let mut actual = String::new();
    archive
        .by_name("minecraft.log")?
        .read_to_string(&mut actual)?;
    assert_eq!(actual, text);

    Ok(())
}
