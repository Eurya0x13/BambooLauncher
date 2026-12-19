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
    use crate::minecraft::Loader::Fabric;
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
    use crate::minecraft::Loader::Fabric;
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
#[ignore = "uses Modrinth and downloads one real client mod into a temporary directory"]
fn live_modrinth_repair() -> anyhow::Result<()> {
    use crate::minecraft::{
        Job,
        Loader::Fabric,
        modrinth::{InstalledMod, ModRecord, RepairRequest},
    };
    let root = tempfile::tempdir()?;
    let mods = root.path().join("game/mods");
    std::fs::create_dir_all(&mods)?;
    std::fs::write(
        mods.join("consumer.jar"),
        jar(&[(
            "fabric.mod.json",
            br#"{"id":"consumer","version":"1","depends":{"lithium":"*"}}"#,
        )]),
    )?;
    let installed = vec![InstalledMod {
        record: ModRecord::local("consumer.jar"),
        enabled: true,
    }];
    let target = audit(&mods, Fabric, "1.21.4", Some("0.17.3"))?
        .findings
        .remove(0)
        .repair
        .unwrap();
    let job = Job::start_repair(RepairRequest {
        directory: root.path().into(),
        game: "1.21.4".into(),
        loader: Fabric,
        build: Some("0.17.3".into()),
        installed: installed.clone(),
        target,
    })?;
    let plan = job.wait_result()?;

    assert_eq!(plan.files()[0].record.project_id, "gvQqBUqZ");
    assert_eq!(std::fs::read_dir(&mods)?.count(), 1);
    let (stage, files, original) = plan.verify(root.path(), installed)?;
    assert!(original.is_none());

    for f in files {
        std::fs::rename(
            stage.path().join(&f.record.filename),
            mods.join(f.record.filename),
        )?;
    }

    assert!(
        audit(&mods, Fabric, "1.21.4", Some("0.17.3"))?
            .findings
            .is_empty()
    );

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
