use super::*;

#[test]
fn launch_arguments_use_the_selected_accounts_real_session() {
    use crate::minecraft::account::microsoft::Session;
    use uuid::Uuid;

    let uuid = Uuid::from_u128(123);
    let mut variables = HashMap::new();
    account_arguments(&mut variables, "Offline", uuid, None);
    assert_eq!(variables["auth_access_token"], "0");
    assert_eq!(variables["user_type"], "legacy");
    assert_eq!(variables["user_properties"], "{}");

    let client_id = Uuid::from_u128(456);
    let session = Session {
        name: "RenamedPlayer".into(),
        client_id,
        token: "fixture".into(),
        xuid: Some("987".into()),
        expires_at: std::time::SystemTime::now(),
    };
    account_arguments(&mut variables, "OldName", uuid, Some(session));
    assert_eq!(variables["auth_player_name"], "RenamedPlayer");
    assert_eq!(variables["auth_uuid"], uuid.simple().to_string());
    assert_eq!(
        variables["auth_session"],
        format!("token:fixture:{}", uuid.simple())
    );
    assert_eq!(variables["auth_access_token"], "fixture");
    assert_eq!(variables["auth_xuid"], "987");
    assert_eq!(variables["clientid"], client_id.to_string());
    assert_eq!(variables["user_type"], "msa");

    let external: crate::minecraft::account::external::Account =
        serde_json::from_value(serde_json::json!({
            "server": "https://example.org/api/yggdrasil/",
            "profile": {"id": uuid, "name": "ExternalPlayer"},
            "client": "test-client", "token": "external-session"
        }))
        .unwrap();
    assert_ne!(external.key(), uuid);
    external_arguments(&mut variables, &external);
    assert_eq!(variables["auth_uuid"], uuid.simple().to_string());
    assert_eq!(variables["auth_player_name"], "ExternalPlayer");
    assert_eq!(variables["auth_access_token"], "external-session");
    assert_eq!(
        variables["auth_session"],
        format!("token:external-session:{}", uuid.simple())
    );
    assert_eq!(variables["user_type"], "mojang");
    assert_ne!(variables["auth_xuid"], "987");
}

#[test]
fn android_text_input_uses_the_legacy_agent_without_renderer_hooks() {
    use game_agent::{AndroidAgent, android_input_only_entry};

    let old_forge = "cpw.mods.modlauncher.Launcher";
    assert!(android_input_only_entry(Loader::Forge, true, old_forge));
    assert!(!android_input_only_entry(Loader::Forge, false, old_forge));
    assert!(!android_input_only_entry(Loader::Vanilla, true, old_forge));
    assert_eq!(
        game_agent::loader(Loader::Forge, true, old_forge, false),
        None
    );

    for (loader, main) in [
        (
            Loader::Fabric,
            "net.fabricmc.loader.impl.launch.knot.KnotClient",
        ),
        (
            Loader::Quilt,
            "org.quiltmc.loader.impl.launch.knot.KnotClient",
        ),
    ] {
        assert!(game_agent::loader(loader, true, main, false).is_some());
        assert!(!android_input_only_entry(loader, true, main));
    }

    assert_eq!(
        AndroidAgent::select(true, false, false),
        AndroidAgent::TextInputOnly
    );
    assert_eq!(
        AndroidAgent::select(false, false, true),
        AndroidAgent::TextInputOnly
    );
    assert_eq!(
        AndroidAgent::select(true, true, false),
        AndroidAgent::LegacyLwjgl
    );
    assert_eq!(
        AndroidAgent::select(false, false, false),
        AndroidAgent::Modern
    );
}

#[test]
fn local_game_version_requires_both_the_profile_and_client() -> Result<()> {
    let data = tempfile::tempdir()?;
    let root = data.path();
    let cache = root.join("minecraft");
    let version = "1.12.2";
    let profile = version_file(&cache, version, "json");
    let client = version_file(&cache, version, "jar");

    fs::create_dir_all(profile.parent().unwrap())?;
    fs::write(profile, "{}")?;
    assert!(!has_local_game_version(root, version));
    fs::write(&client, [])?;
    assert!(!has_local_game_version(root, version));
    fs::write(&client, b"client")?;
    assert!(has_local_game_version(root, version));
    assert!(!has_local_game_version(root, ""));

    Ok(())
}

#[test]
fn normalizes_java_module_options_for_the_invocation_api() -> Result<()> {
    let arguments = [
        "-cp",
        "/game/client.jar",
        "-p",
        "/game/modules with a space",
        "--add-modules",
        "ALL-MODULE-PATH",
        "--add-opens",
        "java.base/java.util.jar=example",
        "--add-exports=java.base/sun.security.util=example",
        "-Dother=untouched",
        "-Djava.library.path=/wrong",
        "-Xmx2g",
    ]
    .map(str::to_owned);
    assert_eq!(
        jvm::invocation_arguments(&arguments)?,
        [
            "--module-path=/game/modules with a space",
            "--add-modules=ALL-MODULE-PATH",
            "--add-opens=java.base/java.util.jar=example",
            "--add-exports=java.base/sun.security.util=example",
            "-Dother=untouched",
            "-Xmx2g",
        ]
    );
    assert!(jvm::invocation_arguments(&["-p".into(), "-Xmx2g".into()]).is_err());
    Ok(())
}

#[test]
fn android_request_reserves_native_host_arguments() {
    let fields = std::array::from_fn(|_| String::new());
    for (legacy, vulkan, java_limit, game_limit) in [
        (true, false, 241, 508),
        (false, false, 239, 512),
        (false, true, 238, 512),
    ] {
        let mut java = vec!["-Xint".into(); java_limit];
        let mut game = vec![String::new(); game_limit];
        assert!(jvm::launch_request(&fields, &java, &game, legacy, vulkan).is_ok());
        java.push("-Xint".into());
        assert!(jvm::launch_request(&fields, &java, &game, legacy, vulkan).is_err());
        java.pop();
        game.push(String::new());
        assert!(jvm::launch_request(&fields, &java, &game, legacy, vulkan).is_err());
    }
}

#[test]
fn android_request_preserves_fields_and_counts_terminators() -> Result<()> {
    let mut fields = std::array::from_fn(|i| i.to_string());
    let java = ["-Xint".into()];
    let game = ["中文".to_owned(), String::new()];
    let encode = |fields: &[String; 12]| jvm::launch_request(fields, &java, &game, false, false);
    let bytes = encode(&fields)?;
    let split: Vec<_> = std::str::from_utf8(&bytes)?
        .split_terminator('\0')
        .collect();
    assert_eq!(&split[..12], fields);
    assert_eq!(&split[12..], ["1", "-Xint", "中文", ""]);

    fields[5].push_str(&"a".repeat(1024 * 1024 - bytes.len()));
    assert_eq!(encode(&fields)?.len(), 1024 * 1024);
    fields[5].push('a');
    assert!(encode(&fields).is_err());
    fields[5] = "bad\0field".into();
    assert!(encode(&fields).is_err());
    Ok(())
}

#[test]
fn cancellation_and_process_handoff_are_mutually_exclusive() -> Result<()> {
    let cancelled = LaunchControl::default();
    assert!(cancelled.cancel());
    assert!(cancelled.begin_launch().is_err());

    let starting = LaunchControl::default();
    starting.begin_launch()?;
    assert!(!starting.cancel());
    starting.0.control.check_cancelled()?;

    Ok(())
}

#[test]
fn detects_same_size_damage_in_a_loader_output_outside_the_classpath() -> Result<()> {
    use serde_json::json;
    use sha1::{Digest as _, Sha1};

    let directory = tempfile::tempdir()?;
    let cache = directory.path();
    let profile_path = version_file(cache, "fixture-loader", "json");

    fs::create_dir_all(profile_path.parent().unwrap())?;
    let profile =
        br#"{"id":"fixture-loader","inheritsFrom":"fixture-game","mainClass":"test.Loader"}"#;
    fs::write(&profile_path, profile)?;
    let path = Path::new("libraries/fixture/patch.jar");
    fs::create_dir_all(cache.join(path).parent().unwrap())?;
    let output = b"verified";
    let digest = |data: &[u8]| json!({"size": data.len(), "sha1": hex::encode(Sha1::digest(data))});
    fs::write(
        profile_path.with_file_name("fixture-loader.bamboo-integrity.json"),
        serde_json::to_vec(&json!({
            "profile": digest(profile), "outputs": {(path.to_str().unwrap()): digest(output)},
        }))?,
    )?;
    let control = Control::default();
    let platform = Platform::current()?;
    let mut checker = ArtifactChecker {
        cache,
        control: &control,
        report: &|_| {},
        integrity: true,
        inspect_only: false,
        checked: 0,
        total: None,
        last_update: None,
        verified_outputs: HashMap::new(),
    };

    fs::write(cache.join(path), b"damaged!")?;
    let load = |checker: &mut ArtifactChecker<'_>| {
        checker.loader_layer("fixture-game", "fixture-loader", &platform, "")
    };
    assert!(load(&mut checker).is_err());
    checker.integrity = false;
    load(&mut checker)?;
    checker.integrity = true;
    fs::write(cache.join(path), output)?;
    load(&mut checker)?;
    assert!(checker.verified_outputs.contains_key(&cache.join(path)));

    Ok(())
}

#[test]
fn base_metadata_requires_libraries_and_rejects_same_size_changes() -> Result<()> {
    use serde_json::json;
    use sha1::{Digest as _, Sha1};

    let directory = tempfile::tempdir()?;
    let cache = directory.path();
    let path = version_file(cache, "base", "json");
    fs::create_dir_all(path.parent().unwrap())?;
    let control = Control::default();
    let checker = ArtifactChecker {
        cache,
        control: &control,
        report: &|_| {},
        integrity: true,
        inspect_only: true,
        checked: 0,
        total: None,
        last_update: None,
        verified_outputs: HashMap::new(),
    };
    let read = || read_base(cache, "base", &path, &checker);
    let mut data = json!({
        "id": "base",
        "mainClass": "test.Entry",
        "downloads": {"client": {"url": "", "sha1": "0".repeat(40), "size": 0}},
        "assetIndex": {"id": "test", "url": "", "sha1": "0".repeat(40), "size": 0}
    });
    fs::write(&path, serde_json::to_vec(&data)?)?;
    assert!(read().is_err());

    data["libraries"] = json!([]);
    // An unrecognized extension can contain numbers outside the range of f64.
    let encode = |value: &serde_json::Value| {
        let json = value.to_string();
        format!(r#"{{"extension":1e500,{}"#, &json[1..]).into_bytes()
    };
    let original = encode(&data);
    fs::write(&path, &original)?;
    loaders::ProfileIntegrity::remember_vanilla(
        cache,
        "base",
        &hex::encode(Sha1::digest(&original)),
        &control,
    )?;
    let (profile, layer) = read()?;
    assert!(profile.libraries.is_empty());
    assert_eq!(layer.main_class.as_deref(), Some("test.Entry"));

    data["mainClass"] = json!("test.Other");
    let altered = encode(&data);
    assert_eq!(altered.len(), original.len());
    fs::write(&path, &altered)?;
    assert!(read().is_err());

    Ok(())
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn checks_automatically_handoff_to_the_process_only_when_required_files_pass() -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    use serde_json::json;
    use sha1::{Digest as _, Sha1};

    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let cache = root.join("minecraft");
    let instance = root.join("instance");
    let runtimes = root.join("runtimes");

    fs::create_dir(&runtimes)?;
    let java = root.join("java-fixture");
    fs::write(
        &java,
        format!(
            "#!/bin/sh\nif [ \"$1\" = -XshowSettings:properties ]; then\nprintf \
                '%s\\n' 'java.version = 21.0.1' 'os.arch = {}' >&2\nelse\nprintf \
                '%s\\n' \"$@\" > launch-args\nprintf '%s\\n' 'fixture launched'\nif \
                [ -f crash ]; then exit 1; fi\nprintf '%s\\n' 'Created: 1024x512 \
                textures-atlas'\nsleep 0.4\nfi\n",
            std::env::consts::ARCH,
        ),
    )?;
    fs::set_permissions(&java, fs::Permissions::from_mode(0o700))?;
    let java = java.canonicalize()?;
    fs::write(
        runtimes.join("registry.json"),
        serde_json::to_vec(&json!({"custom": [&java]}))?,
    )?;

    let version = "test-launch";
    let sha1 = |data: &[u8]| hex::encode(Sha1::digest(data));
    let asset = b"test.language=present";
    let hash = sha1(asset);
    let name = "minecraft/lang/zh_CN.lang";
    let index = serde_json::to_vec(&json!({
        "virtual": true,
        "objects": {name: {"hash": hash, "size": asset.len()}},
    }))?;
    let object = cache.join("assets/objects").join(&hash[..2]).join(&hash);
    let virtual_asset = cache.join("assets/virtual/fixture").join(name);

    fs::create_dir_all(object.parent().unwrap())?;
    fs::create_dir_all(virtual_asset.parent().unwrap())?;
    fs::write(&object, asset)?;
    fs::write(&virtual_asset, vec![0; asset.len()])?;
    let client = b"healthy!";
    let library = b"fixture library";
    let library_path = cache.join("libraries/fixture/lib.jar");
    let index_path = cache.join("assets/indexes/fixture.json");
    let client_path = version_file(&cache, version, "jar");

    fs::create_dir_all(library_path.parent().unwrap())?;
    fs::write(&library_path, library)?;
    fs::create_dir_all(index_path.parent().unwrap())?;
    fs::create_dir_all(client_path.parent().unwrap())?;
    fs::write(index_path, &index)?;
    fs::write(
        version_file(&cache, version, "json"),
        serde_json::to_vec(&json!({
            "id": version,
            "mainClass": "test.Fixture",
            "javaVersion": {"majorVersion": 21},
            "libraries": [{
                "name": "fixture:lib:1",
                "downloads": {"artifact": {
                    "path": "fixture/lib.jar", "url": "",
                    "sha1": sha1(library), "size": library.len()
                }}
            }],
            "assetIndex": {"id": "fixture", "url": "", "sha1": sha1(&index), "size": index.len()},
            "downloads": {"client": {"url": "", "sha1": sha1(client), "size": client.len()}},
        }))?,
    )?;

    let options = instance.join("game/options.txt");
    fs::create_dir_all(options.parent().unwrap())?;
    use crate::minecraft::settings::JavaScheduling::{GameFirst, System};

    for (bytes, valid, language, crash, java_scheduling) in [
        (b"damaged!", false, None, false, System),
        (client, true, Some(Locale::Chinese), false, GameFirst),
        (client, true, None, false, System),
        (client, true, None, true, GameFirst),
    ] {
        let server = valid.then(|| "[::1]:25566".parse()).transpose()?;
        let profile = version_file(&cache, version, "json");

        if crash {
            let mut value: serde_json::Value = serde_json::from_reader(File::open(&profile)?)?;
            value["arguments"] = json!({"game": [{
                "rules": [{"action": "allow", "features": {"is_quick_play_multiplayer": true}}],
                "value": ["--quickPlayMultiplayer", "${quickPlayMultiplayer}"]
            }]});
            fs::write(profile, serde_json::to_vec(&value)?)?;
        }

        fs::write(&client_path, bytes)?;

        if crash {
            fs::write(options.with_file_name("crash"), [])?;
        }

        fs::write(&options, "lang:en_us\nvolume:0.5\n")?;
        let mut req = Request {
            root: root.to_owned(),
            instance: instance.clone(),
            content: instance.clone(),
            version: version.into(),
            launch_version: version.into(),
            loader: Loader::Vanilla,
            loader_build: None,
            game: GameOptions {
                java: crate::minecraft::settings::JavaChoice::Runtime(java.clone()),
                java_scheduling,
                ..Default::default()
            },
            window_mode: WindowMode::FollowGame,
            check_integrity: true,
            download_source: Default::default(),
            language,
            player: "Fixture".into(),
            uuid: uuid::Uuid::nil(),
            login: Default::default(),
            server,
        };

        if !valid {
            // The read-only tool must work while a launch owns the directory, but
            // the explicit repair must still respect the same exclusive lock.
            let in_use = game_directory::lock(&instance)?;
            let mut completed = Vec::new();
            let (result, inspected) = health::inspect_batch(
                &mut req,
                false,
                |check| {
                    completed.push(match check {
                        health::Check::Java(_) => "java",
                        health::Check::Files(_) => "files",
                        health::Check::Assets(_) => "assets",
                        health::Check::Graphics(_) => "graphics",
                    });
                },
                |req| req.instance.clone(),
            )?;
            assert_eq!(inspected, instance);
            let position = |step| completed.iter().position(|name| *name == step).unwrap();
            assert!(position("java") < position("graphics"));
            completed.sort_unstable();
            assert_eq!(completed, ["assets", "files", "graphics", "java"]);
            assert!(result.java.is_ok());
            assert!(result.files.is_err() && result.assets.is_err());
            assert!(health::inspect_batch(&mut req, true, |_| {}, |_| unreachable!()).is_err());
            drop(in_use);
            assert_eq!(fs::read(&virtual_asset)?, vec![0; asset.len()]);
            assert!(!log_path(&instance).exists());
        } else if language.is_some() {
            let saved = fs::read(log_path(&instance))?;
            let (result, ()) = health::inspect_batch(&mut req, true, |_| {}, |_| ())?;
            assert_eq!(result.assets?, 3);
            assert_eq!(result.files?, 3);
            assert_eq!(fs::read(log_path(&instance))?, saved);
            assert!(!options.with_file_name("launch-args").exists());
            assert_eq!(fs::read_to_string(&options)?, "lang:en_us\nvolume:0.5\n");
            fs::write(&virtual_asset, vec![0; asset.len()])?;
        }

        if valid && !crash && language.is_none() {
            let safe = safe::Session::new(&instance, safe::Exclusions::default())?;
            let game = safe.root().join("game");
            let original = fs::read(&options)?;
            let started = std::cell::Cell::new(false);

            run(
                &req,
                &LaunchControl::default(),
                &|e| {
                    if matches!(e, Event::Started) {
                        started.set(true);
                    }
                },
                Purpose::Isolated(&safe),
            )?;
            assert!(started.get());
            let args = fs::read_to_string(game.join("launch-args"))?;
            assert!(args.contains(&format!("--gameDir\n{}\n", game.display())));
            assert_eq!(fs::read(&options)?, original);
            drop(safe);
            assert!(!game.exists());
        }

        let hooks = instance.join("hooks");
        if hooks.exists() {
            fs::remove_file(&hooks)?;
        }

        let commands = LaunchCommands {
            before:
                r#"/bin/sh -c 'echo "before $BAMBOO_GAME_VERSION" > "$BAMBOO_INSTANCE_DIR/hooks"'"#
                    .into(),
            after: r#"/bin/sh -c 'echo after >> "$BAMBOO_INSTANCE_DIR/hooks"; exit 3'"#.into(),
        };
        let (_, events) = start_with_commands(req, None, commands)?;
        let mut command_events = Vec::new();
        let mut warned = false;
        let mut phases = Vec::new();
        let mut started = false;
        let mut spawned = false;
        let mut checked_assets = false;
        let mut skipped_language = false;

        loop {
            match events.recv_timeout(Duration::from_secs(10))? {
                Event::PhaseStarted(phase) => phases.push(phase),
                Event::FilesChecked {
                    count: 3,
                    total: Some(3),
                    file: None,
                } => checked_assets = true,
                Event::PhaseSkipped(Phase::Language, _) => skipped_language = true,
                Event::BeforeCommand => command_events.push("before"),
                Event::AfterCommand => command_events.push("after"),
                Event::Warning(w) if w.contains("退出后命令") => warned = true,
                Event::ProcessSpawned => {
                    command_events.push("spawn");
                    spawned = true;
                }
                Event::Started => {
                    assert!(spawned);
                    started = true;
                }
                Event::Finished(result) => {
                    assert_eq!(result.is_ok(), valid && !crash, "{result:?}");

                    if let Err(error) = result {
                        let message = format!("{error:#}");
                        assert!(
                            message.contains(if crash {
                                "在完成启动前退出"
                            } else {
                                "没有下载地址"
                            }),
                            "unexpected error for valid={valid}, crash={crash}: {message}"
                        );
                    }

                    break;
                }
                _ => {}
            }
        }

        assert_eq!(warned, valid);

        if valid {
            assert_eq!(command_events, ["before", "spawn", "after"]);
            assert_eq!(fs::read_to_string(&hooks)?, "before test-launch\nafter\n");
        } else {
            assert!(command_events.is_empty() && !hooks.exists());
        }

        assert_eq!(spawned, valid);
        assert_eq!(started, valid && !crash);
        assert_eq!(checked_assets, valid);
        assert_eq!(skipped_language, valid && language.is_none());
        let mut expected = vec![Phase::Java, Phase::Files];
        if valid {
            let received = fs::read_to_string(options.with_file_name("launch-args"))?;
            let classpath = std::env::join_paths([&library_path, &client_path])?;
            assert!(received.contains(&format!("-cp\n{}\n", classpath.to_string_lossy())));
            #[cfg(target_os = "linux")]
            {
                let scheduling = fs::read_to_string(log_path(&instance))?;
                assert_eq!(
                    scheduling.contains("Java scheduling -"),
                    java_scheduling == GameFirst
                );
                assert_eq!(
                    received.contains("-Dmax.bg.threads="),
                    scheduling.contains("max.bg.threads=Some(")
                );
            }

            if crash {
                assert!(received.contains("--quickPlayMultiplayer\n[::1]:25566\n"));
                assert!(!received.contains("--server\n"));
            } else {
                assert!(received.contains("--server\n::1\n--port\n25566\n"));
            }

            expected.extend([Phase::Assets, Phase::Graphics]);

            if language.is_some() {
                expected.push(Phase::Language);
            }

            expected.push(Phase::Start);
            assert_eq!(fs::read(&virtual_asset)?, asset);
            assert_eq!(fs::read(&object)?, asset);
        }

        assert_eq!(phases, expected);
        let settings = fs::read_to_string(&options)?;
        assert!(settings.contains("volume:0.5"));
        assert!(settings.contains(if language.is_some() {
            "lang:zh_CN"
        } else {
            "lang:en_us"
        }));
        assert_eq!(
            fs::read_to_string(log_path(&instance))?.contains("fixture launched"),
            valid
        );
    }

    Ok(())
}

#[test]
fn uses_language_codes_available_in_the_installed_game() -> Result<()> {
    let assets = tempfile::tempdir()?;
    let client = assets.path().join("client.jar");
    let mut archive = zip::ZipWriter::new(File::create(&client)?);

    archive.start_file(
        "assets/minecraft/lang/en_us.json",
        zip::write::SimpleFileOptions::default(),
    )?;
    archive.write_all(b"{}")?;
    archive.finish()?;
    let hash = "c38a952929c01365a291a0d764012dd7bf061799";
    let mut index = AssetIndex {
        objects: Default::default(),
        virtual_assets: false,
        map_to_resources: false,
    };
    index.objects.insert(
        "minecraft/lang/zh_CN.lang".into(),
        super::super::manifest::Asset {
            hash: hash.into(),
            size: 12,
        },
    );
    assert_eq!(
        installed_language(Locale::English, &index, assets.path(), &client),
        Some("en_us")
    );
    assert_eq!(
        installed_language(Locale::Chinese, &index, assets.path(), &client),
        None
    );
    let objects = assets.path().join("objects").join(&hash[..2]);
    fs::create_dir_all(&objects)?;
    fs::write(objects.join(hash), "legacy=value")?;
    assert_eq!(
        installed_language(Locale::Chinese, &index, assets.path(), &client),
        Some("zh_CN")
    );

    Ok(())
}

#[test]
fn substitutes_arguments_without_splitting_user_paths() -> Result<()> {
    let variables = HashMap::from([
        ("game_directory", "/data/My World".into()),
        ("auth_uuid", "123".into()),
    ]);
    assert_eq!(
        expand("-Ddir=${game_directory}/${auth_uuid}", &variables)?,
        "-Ddir=/data/My World/123"
    );
    assert!(expand("${unknown}", &variables).is_err());
    Ok(())
}
