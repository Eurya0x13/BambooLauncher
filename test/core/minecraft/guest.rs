use super::*;

#[test]
fn rejects_wrong_platform_and_unrelated_paths() {
    assert!(eligible("natives/linux-aarch64/libvoice.so"));
    assert!(eligible("linux/arm64/x.so"));
    assert!(eligible(
        "org/xerial/snappy/native/Linux/aarch64/libsnappyjava.so"
    ));
    assert!(eligible("LINUX/ARM64/libmixed.so"));
    assert!(!eligible("Linux-Musl/aarch64/libwrong.so"));

    for path in [
        "notlinux-aarch64/x.so",
        "../linux-arm64/x.so",
        "linux-x86_64/x.so",
        "/linux-arm64/x.so",
    ] {
        assert!(!eligible(path));
    }

    assert!(elf::parse(&[0; 64]).is_err());
}

#[test]
fn versions_are_scoped_to_one_launch_and_cycles_terminate() {
    for version in ["v1", "v2"] {
        let needs = ("a.so".into(), BTreeSet::from([version.into()]));
        let paths = resolve(needs.clone(), &Runtime::new(), |name| {
            Ok((
                format!("{version}-{name}"),
                elf::Image {
                    soname: Some(name.into()),
                    exports: BTreeSet::from([version.into()]),
                    needs: BTreeMap::from([(
                        (if name == "a.so" { "b.so" } else { "a.so" }).into(),
                        BTreeSet::new(),
                    )]),
                },
            ))
        })
        .unwrap();
        assert_eq!(
            paths,
            BTreeSet::from([format!("{version}-a.so"), format!("{version}-b.so")])
        );
        assert!(resolve(needs, &runtime_versions("a.so"), |_| unreachable!()).is_err());
    }
}

#[test]
fn external_roots_recheck_versions_without_polluting_the_sdk() -> Result<()> {
    let sdk = runtime_versions("libc.so.6\tv1\tv20\nlibc.so.60\tv2");
    let root = ("codec.so".into(), BTreeSet::new());
    let mut calls = Vec::new();

    for required in ["v2", "v1"] {
        let result = resolve(root.clone(), &sdk, |name| {
            calls.push(name.to_owned());
            ensure!(name == "codec.so");
            Ok((
                "codec".into(),
                elf::Image {
                    soname: Some(name.into()),
                    needs: Versions::from([(
                        "libc.so.6".into(),
                        BTreeSet::from([required.into()]),
                    )]),
                    ..Default::default()
                },
            ))
        });
        if required == "v2" {
            let message = result.unwrap_err().to_string();
            assert!(message.contains("incompatible GNU dependency libc.so.6"));
        } else {
            assert_eq!(result?, BTreeSet::from(["codec".into()]));
        }
    }

    assert_eq!(calls, ["codec.so", "codec.so"]);
    Ok(())
}

// Recreate the staged SDK's TSV rows from the actual ELF version definitions.
fn verify_sdk_dependencies(needs: Versions, exports: &Versions) -> Result<()> {
    let mut table = String::new();
    for (name, versions) in exports {
        table.push_str(name);
        for version in versions {
            table.push('\t');
            table.push_str(version);
        }
        table.push('\n');
    }

    let runtime = runtime_versions(&table);
    for root in needs {
        assert!(resolve(root, &runtime, |n| anyhow::bail!("missing {n}"))?.is_empty());
    }

    Ok(())
}

#[test]
fn sdk_resolution_requires_exact_version_fields_and_sonames() -> Result<()> {
    let sdk = runtime_versions("liba.so\tv10\tv2\tv3\nlibb.so\n");
    let required = BTreeSet::from(["v2".into(), "v3".into()]);
    for root in [
        ("liba.so".into(), required),
        ("libb.so".into(), BTreeSet::new()),
    ] {
        assert!(resolve(root, &sdk, |_| unreachable!())?.is_empty());
    }

    let wrong = ("liba.so".into(), BTreeSet::from(["v1".into()]));
    assert!(resolve(wrong, &sdk, |_| unreachable!()).is_err());
    let missing = ("liba.so.1".into(), BTreeSet::new());
    let result = resolve(missing, &sdk, |name| {
        assert_eq!(name, "liba.so.1");
        anyhow::bail!("unavailable")
    });
    assert!(result.is_err());
    Ok(())
}

#[test]
#[ignore = "requires an original mod jar and borrowed SDK"]
fn voice_and_cache() -> Result<()> {
    let mut plan = Plan::default();
    let jar = std::env::var("BAMBOO_TEST_VOICE_JAR")?;
    let mut budget = Budget::default();

    plan.scan(Path::new(&jar), Some(Loader::Forge), &mut budget)?;
    assert!(plan.approved.is_empty());
    plan.scan(Path::new(&jar), Some(Loader::Fabric), &mut budget)?;
    assert_eq!(plan.approved.len(), 4);
    let sdk = std::env::var("BAMBOO_ANDROID_JNI_SDK")?;
    let mut runtime = Versions::new();

    for n in plan.needs.keys() {
        let image = elf::parse(&fs::read(Path::new(&sdk).join("glibc-libs").join(n))?)?;
        runtime.insert(n.clone(), image.exports);
    }

    verify_sdk_dependencies(plan.needs, &runtime)?;

    let temp = tempfile::tempdir()?;
    let lib = "libm.so.6";
    let bytes = fs::read(Path::new(&sdk).join("glibc-libs").join(lib))?;
    let hash = sha(&bytes);

    cache_image(temp.path(), lib, &hash, || Ok(bytes.clone()))?;
    cache_image(temp.path(), lib, &hash, || unreachable!())?;
    let file = temp.path().join(&hash).join(lib);
    fs::remove_file(&file)?;
    fs::write(&file, b"bad")?;
    assert!(cache_image(temp.path(), lib, &hash, || Ok(vec![])).is_err());
    cache_image(temp.path(), lib, &hash, || Ok(bytes))?;
    assert_eq!(sha(&fs::read(file)?), hash);

    Ok(())
}

#[test]
fn unknown_library_does_not_start_a_download() {
    let temp = tempfile::tempdir().unwrap();
    let provider = Provider::new(temp.path()).unwrap();
    assert!(provider.get("libunknown.so").is_err());
    assert!(!temp.path().join("glibc-guest").exists());
    assert!(debian::extract(b"invalid", "x").is_err());
}

#[test]
#[ignore = "requires the signed Debian index fixtures"]
fn debian_payloads() -> Result<()> {
    let dir = std::env::var("BAMBOO_DEBIAN_FIXTURES")?;
    let helper = std::env::var("BAMBOO_GUEST_HELPER")?;
    let mut jar = ZipArchive::new(File::open(helper)?)?;
    let mut runtime = String::new();

    jar.by_name("bamboo-glibc/versions.tsv")?
        .read_to_string(&mut runtime)?;
    let mut available: Versions = runtime
        .lines()
        .map(|line| {
            let mut f = line.split('\t');
            (f.next().unwrap().to_owned(), f.map(str::to_owned).collect())
        })
        .collect();
    let mut needs = Versions::new();

    for row in include_str!("../../../crates/launch/src/minecraft/launch/guest/debian.tsv").lines()
    {
        let f: Vec<_> = row.split('\t').collect();
        let deb = fs::read(Path::new(&dir).join(Path::new(f[5]).file_name().unwrap()))?;
        assert_eq!(sha(&deb), f[6]);
        let data = debian::extract(&deb, f[2])?;
        assert_eq!(sha(&data), f[1]);
        let image = elf::parse(&data)?;
        assert_eq!(image.soname.as_deref(), Some(f[0]));
        assert!(available.insert(f[0].to_owned(), image.exports).is_none());

        for (n, v) in image.needs {
            needs.entry(n).or_default().extend(v);
        }
    }

    verify_sdk_dependencies(needs, &available)
}

#[test]
#[ignore = "requires Debian HTTPS on first run"]
fn debian_network() -> Result<()> {
    let dir = std::env::var("BAMBOO_GUEST_TEST_DIR")?;
    let root = Path::new(&dir);
    let provider = Provider::new(root)?;
    let (_, png) = provider.get("libpng16.so.16")?;

    assert!(png.needs.contains_key("libz.so.1"));
    let (hash, _) = provider.get("libz.so.1")?;
    assert!(
        root.join("glibc-guest/dependencies")
            .join(&hash)
            .join("libz.so.1")
            .is_file()
    );

    Ok(())
}

#[test]
#[ignore = "requires the staged SDK helper and Debian fixtures"]
fn launch_manifest_is_private_and_minimal() -> Result<()> {
    let helper = std::env::var("BAMBOO_GUEST_HELPER")?;
    let fixtures = std::env::var("BAMBOO_DEBIAN_FIXTURES")?;
    let root = tempfile::tempdir()?;
    let mods = root.path().join("mods");

    fs::create_dir(&mods)?;
    let log = root.path().join("log");
    File::create(&log)?;
    let mut jar = zip::ZipWriter::new(File::create(mods.join("test.jar"))?);
    let options = zip::write::SimpleFileOptions::default();
    jar.start_file("fabric.mod.json", options)?;
    jar.write_all(b"{}")?;
    jar.start_file("natives/linux-arm64/libpng.so", options)?;
    let lock = include_str!("../../../crates/launch/src/minecraft/launch/guest/debian.tsv");
    let fields = |prefix: &str| {
        lock.lines()
            .find(|l| l.starts_with(prefix))
            .unwrap()
            .split('\t')
            .collect::<Vec<_>>()
    };
    let png = fields("libpng16.so.16\t");
    let z = fields("libz.so.1\t");
    let bytes = fs::read(Path::new(&fixtures).join(Path::new(png[2]).file_name().unwrap()))?;

    jar.write_all(&bytes)?;
    jar.finish()?;
    let cache = root.path().join("glibc-guest/dependencies");
    let zbytes = fs::read(Path::new(&fixtures).join(Path::new(z[2]).file_name().unwrap()))?;
    cache_image(&cache, z[0], z[1], || Ok(zbytes))?;
    let session = tempfile::tempdir_in(root.path())?;
    prepare(
        Sources {
            game: root.path(),
            loader: Loader::Fabric,
            classpath: &[],
            libraries: &root.path().join("libraries"),
        },
        Path::new(&helper),
        session.path(),
        root.path(),
        &log,
        &mut Vec::new(),
    )?;
    assert_eq!(
        fs::read_to_string(session.path().join("guest-images.tsv"))?,
        format!("{}\t{}\n{}\tdependency\n", png[1], bytes.len(), z[1]),
        "{}",
        fs::read_to_string(&log)?
    );
    assert!(!cache.join(png[1]).exists());
    assert!(!root.path().join("glibc-guest/packages").exists());
    let next = tempfile::tempdir_in(root.path())?;
    fs::rename(mods.join("test.jar"), mods.join("test.jar.disabled"))?;
    prepare(
        Sources {
            game: root.path(),
            loader: Loader::Fabric,
            classpath: &[],
            libraries: &root.path().join("libraries"),
        },
        Path::new(&helper),
        next.path(),
        root.path(),
        &log,
        &mut Vec::new(),
    )?;
    assert!(!next.path().join("guest-images.tsv").exists());

    Ok(())
}

#[test]
fn classpath_only_uses_selected_libraries() -> Result<()> {
    let root = tempfile::tempdir()?;
    let libs = root.path().join("libraries");
    fs::create_dir(&libs)?;
    let chosen = libs.join("chosen.jar");
    File::create(&chosen)?;
    let escape = root.path().join("outside.jar");
    File::create(&escape)?;
    File::create(libs.join("unused.jar"))?;
    let link = libs.join("linked.jar");
    std::os::unix::fs::symlink(&escape, &link)?;
    let classpath = [&chosen, &chosen, &escape, &link].map(|p| p.display().to_string());
    let sources = Sources {
        loader: Loader::Vanilla,
        game: root.path(),
        libraries: &libs,
        classpath: &classpath,
    };
    assert_eq!(
        sources.paths()?,
        BTreeMap::from([(chosen.canonicalize()?, None)])
    );

    Ok(())
}

#[test]
#[ignore = "requires original Maven JARs from the codec fixtures"]
fn original_codec_jars_and_nested_libraries() -> Result<()> {
    let dir = std::env::var("BAMBOO_CODEC_FIXTURES")?;
    let fixtures = Path::new(&dir);
    let mut plan = Plan::default();
    let mut budget = Budget::default();
    let tmp = tempfile::tempdir()?;
    let mut outer = zip::ZipWriter::new(File::create(tmp.path().join("mod.jar"))?);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    outer.start_file("fabric.mod.json", options)?;
    outer.write_all(b"{}")?;
    outer.start_file("META-INF/jars/broken.jar", options)?;
    outer.write_all(&[0; 64])?;

    for file in [
        "lz4-java-1.8.0.jar",
        "snappy-java-1.1.10.12.jar",
        "zstd-jni-1.5.7-4.jar",
        "zstd-jni-1.5.7-6.jar",
    ] {
        let jar = fixtures.join(file);
        plan.scan(&jar, None, &mut budget)?;
        outer.start_file(format!("META-INF/jars/{file}"), options)?;
        std::io::copy(&mut File::open(jar)?, &mut outer)?;
    }

    outer.finish()?;
    assert_eq!(plan.approved.len(), 4);
    let mut nested = Plan::default();
    let source = tmp.path().join("mod.jar");
    nested.scan(&source, Some(Loader::NeoForge), &mut budget)?;
    assert!(nested.approved.is_empty());
    nested.scan(&source, Some(Loader::Quilt), &mut budget)?;
    assert_eq!(plan.approved, nested.approved);
    let mut limited = Budget {
        nested: 32,
        ..Default::default()
    };
    let mut blocked = Plan::default();
    blocked.scan(&source, Some(Loader::Fabric), &mut limited)?;
    assert!(blocked.approved.is_empty());

    Ok(())
}

#[test]
#[ignore = "requires the staged helper and ARM64 codec fixtures"]
fn sqlite_jdbc_respects_android_and_user_overrides() -> Result<()> {
    let root = tempfile::tempdir()?;
    let helper = std::env::var("BAMBOO_GUEST_HELPER")?;
    let fixtures = std::env::var("BAMBOO_CODEC_FIXTURES")?;
    let mut jar = ZipArchive::new(File::open(Path::new(&fixtures).join("lz4-java-1.8.0.jar"))?)?;
    let mut bytes = Vec::new();

    jar.by_name("net/jpountz/util/linux/aarch64/liblz4-java.so")?
        .read_to_end(&mut bytes)?;
    let mods = root.path().join("mods");
    fs::create_dir(&mods)?;

    for (android, custom) in [(false, false), (true, false), (false, true)] {
        let mut jar = zip::ZipWriter::new(File::create(mods.join("jdbc.jar"))?);
        let options = zip::write::SimpleFileOptions::default();
        jar.start_file("fabric.mod.json", options)?;
        jar.start_file("example/sqlite/SQLiteJDBCLoader.class", options)?;
        jar.start_file(
            "example/sqlite/native/Linux/aarch64/libsqlitejdbc.so",
            options,
        )?;
        jar.write_all(&bytes)?;

        if android {
            jar.start_file(
                "example/sqlite/native/Linux-Android/aarch64/libsqlitejdbc.so",
                options,
            )?;
        }

        jar.finish()?;
        let session = tempfile::tempdir_in(root.path())?;
        let mut jvm = Vec::new();

        if custom {
            jvm.push("-Dexample.sqlite.lib.path=/user".into());
        }

        let before = jvm.clone();
        prepare(
            Sources {
                game: root.path(),
                loader: Loader::Fabric,
                classpath: &[],
                libraries: &root.path().join("libraries"),
            },
            Path::new(&helper),
            session.path(),
            root.path(),
            &root.path().join("log"),
            &mut jvm,
        )?;
        let dir = session.path().join("example.sqlite");
        if android || custom {
            assert_eq!(before, jvm);
            assert!(!dir.exists());
        } else {
            assert_eq!(
                jvm[0],
                format!("-Dexample.sqlite.lib.path={}", dir.display())
            );
            assert_eq!(fs::read(dir.join("libsqlitejdbc.so"))?, bytes);
        }
    }

    Ok(())
}
