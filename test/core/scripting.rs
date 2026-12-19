use super::LuaRuntime;

#[test]
fn runs_lua_55_source_and_returns_values() {
    let lua = LuaRuntime::new().unwrap();
    let result: (String, i64) = lua
        .run(
            "=named_varargs",
            br#"
                local function count(...values)
                    return values.n
                end
                return _VERSION, count(1, nil, 3)
            "#,
        )
        .unwrap();
    assert_eq!(result, ("Lua 5.5".into(), 3));
}

#[test]
fn keeps_states_separate_and_preserves_script_errors() {
    let first = LuaRuntime::new().unwrap();
    let second = LuaRuntime::new().unwrap();
    let error = first
        .run::<()>("@broken.lua", b"value = 42\nerror('script failed')")
        .unwrap_err();

    assert!(error.to_string().contains("broken.lua:2: script failed"));
    assert_eq!(first.run::<i64>("=first", b"return value").unwrap(), 42);
    assert!(
        second
            .run::<bool>("=second", b"return value == nil")
            .unwrap()
    );
}

#[test]
fn exposes_only_the_selected_libraries_and_runs_text_chunks() {
    let lua = LuaRuntime::new().unwrap();
    let restricted: bool = lua
        .run(
            "=libraries",
            br#"return os == nil and io == nil and debug == nil and package == nil
                and require == nil and load == nil and loadfile == nil and dofile == nil"#,
        )
        .unwrap();
    assert!(restricted);

    let bytecode: mlua::LuaString = lua
        .run("=dump", b"return string.dump(function() return 1 end)")
        .unwrap();
    let error = lua
        .run::<i64>("=bytecode", &bytecode.as_bytes())
        .unwrap_err();
    assert!(matches!(error, mlua::Error::SyntaxError { .. }));
}

#[test]
fn requires_the_native_downloader_as_an_ordinary_lua_module() {
    let root = tempfile::tempdir().unwrap();
    let lua = LuaRuntime::with_downloader(root.path().to_owned()).unwrap();
    let module_is_cached = lua
        .run::<bool>(
            "=native-module",
            br#"
                local downloader = require("bamboo.downloader")
                return require("bamboo.downloader") == downloader
                    and type(downloader.download) == "function"
                    and package == nil
            "#,
        )
        .unwrap();

    assert!(module_is_cached);
    assert!(
        lua.run::<()>("=unavailable", b"require('missing')")
            .is_err()
    );
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
}

#[test]
fn native_download_binding_tracks_a_real_transfer_without_a_view() {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        net::TcpListener,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    use sha1::{Digest as _, Sha1};

    let root = tempfile::tempdir().unwrap();
    let data = vec![0x6a_u8; 256 * 1024];
    let sha1 = hex::encode(Sha1::digest(&data));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/artifact", server.local_addr().unwrap());
    let (release, ready) = mpsc::channel();
    let body = data.clone();
    let worker = thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = BufReader::new(&stream);
        loop {
            let mut header = String::new();
            if request.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                break;
            }
        }

        let len = body.len();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        stream.write_all(&body[..len / 2]).unwrap();
        ready.recv_timeout(Duration::from_secs(8)).unwrap();
        stream.write_all(&body[len / 2..]).unwrap();
    });

    let downloader =
        crate::minecraft::artifact_download::Downloader::fixture(root.path().to_owned());
    let lua = LuaRuntime::with_native_downloader(downloader).unwrap();
    let start = format!(
        r#"
            local download = require("bamboo.downloader").download
            a = download {{ url = "{url}", filename = "payload.bin", sha1 = "{sha1}", size = {} }}
            binding = a.progress
            assert(rawequal(binding, a.progress))
        "#,
        data.len(),
    );

    lua.run::<()>("=main.lua", start.as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let progress = lua
            .run::<Option<f32>>("=progress", b"return binding:get()")
            .unwrap();

        if progress == Some(0.5) {
            break;
        }

        assert!(
            Instant::now() < deadline,
            "binding never reported halfway: {progress:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }

    lua.run::<()>(
        "=pause",
        br#"
        local progress = a:snapshot()
        assert(progress.stage == "content_file" and progress.file == "payload.bin")
        assert(progress.bytes * 2 == progress.total_bytes)
        assert(a:pause() and a.state == "paused" and a.result == nil)
        assert(not pcall(function() a:wait() end))
        assert(a:resume() and a.state == "running")
    "#,
    )
    .unwrap();
    release.send(()).unwrap();
    let path = lua
        .run::<String>(
            "=finished",
            br#"
        local path = a:wait()
        assert(a.state == "completed" and a.result == path and a.error == nil)
        assert(a.bytes == a.total_bytes and binding:get() == 1)
        return a:wait()
    "#,
        )
        .unwrap();

    assert!(std::path::Path::new(&path).starts_with(root.path()));
    assert_eq!(std::fs::read(path).unwrap(), data);
    worker.join().unwrap();
}

#[test]
fn core_modules_compose_in_one_main_lua_without_a_window() {
    use std::io::Write as _;

    let root = tempfile::tempdir().unwrap();
    let version = root.path().join("minecraft/versions/1.21.4");
    std::fs::create_dir_all(&version).unwrap();
    std::fs::write(version.join("1.21.4.json"), b"{}").unwrap();
    std::fs::write(version.join("1.21.4.jar"), b"local fixture").unwrap();
    let jar_path = root.path().join("example.jar");
    let mut jar = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
    jar.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    jar.write_all(br#"{"schemaVersion":1,"id":"example","version":"1"}"#)
        .unwrap();
    jar.finish().unwrap();

    let lua = LuaRuntime::with_core_modules(root.path().to_owned()).unwrap();
    let (staged, file): (String, String) = lua
        .run(
            "=main.lua",
            br#"
                local platform = require("bamboo.platform")
                local settings = require("bamboo.settings")
                local accounts = require("bamboo.accounts")
                local minecraft = require("bamboo.minecraft")
                local loaders = require("bamboo.loaders")
                local installation = require("bamboo.installation")
                local java = require("bamboo.java")
                local launch = require("bamboo.launch")
                local migration = require("bamboo.migration")
                local packs = require("bamboo.packs")
                local modrinth = require("bamboo.modrinth")
                local curseforge = require("bamboo.curseforge")
                local images = require("bamboo.images")
                local i18n = require("bamboo.i18n")
                local default = settings.defaults()
                assert(default.check_integrity)
                assert(settings.resolve({jvm_args = "-Xmx2G"}, default.game).jvm_args == "-Xmx2G")
                assert(settings.jvm_arguments('-Xmx2G "-Dkey=a b"')[2] == "-Dkey=a b")
                local player = accounts.offline(" Steve ")
                assert(player.name == "Steve"
                    and player.uuid == "5627dd98-e6be-3c21-b8a8-e92344183641")
                assert(i18n.resolve("en-US") == "en-US")
                assert(minecraft.has_version("1.21.4"))
                assert(not minecraft.has_version("../1.21.4"))
                assert(loaders.available[1] == "Vanilla")
                assert(launch.log_path("fixture"):find("latest-launch.log", 1, true))
                assert(type(launch.start) == "function")
                assert(type(java.discover) == "function" and type(java.install) == "function")
                assert(type(packs.scan_export) == "function")
                assert(type(migration.discover) == "function")
                assert(type(curseforge.search) == "function")
                assert(images.thumbnail_png("invalid image", 16, 16) == nil)
                local search = modrinth.pack_game_versions { candidates = {} }
                assert(type(search:wait()) == "table" and #search:wait() == 0)
                assert(search.state == "completed")
                local stage = installation.prepare_local_mods {
                    directory = platform.data_directory,
                    loader = "Fabric",
                    files = {{path = platform.data_directory .. "/example.jar"}},
                }
                local result = stage:wait()
                assert(result.kind == "mods" and stage.state == "completed")
                assert(result.info.mods[1].name == "example")
                assert(stage.result.directory == result.directory)
                retained = result
                return result.directory, result.info.mods[1].filename
            "#,
        )
        .unwrap();
    let staged = std::path::PathBuf::from(staged);

    assert_eq!(file, "example.jar");
    assert_eq!(
        std::fs::read(staged.join(file)).unwrap(),
        std::fs::read(jar_path).unwrap()
    );
    drop(lua);
    assert!(
        !staged.exists(),
        "the staged result owns its temporary directory"
    );
}
