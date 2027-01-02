use super::*;
use serde_json::json;

fn release(platform: &str, data: &[u8]) -> Package {
    Package {
        platform: if platform == LINUX { LINUX } else { WINDOWS },
        size: data.len() as u64,
        sha256: hex::encode(Sha256::digest(data)),
        version: "1.0.1".into(),
    }
}

fn tarball(binary: &[u8]) -> Result<Vec<u8>> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));

    for (name, data) in [("bamboo-launcher", binary), ("LICENSE", &b"copyright"[..])] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        header.set_size(data.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, name, data)?;
    }

    Ok(tar.into_inner()?.finish()?)
}

#[test]
fn only_one_exact_uploaded_asset_with_sha256_is_installable() -> Result<()> {
    let version = Version::parse("1.0.1")?;
    let mut valid = json!({"name":format!("BambooLauncher-v{version}-{LINUX}"),
    "size":200,
    "state":"uploaded",
    "digest":format!("sha256:{}","a".repeat(64))});
    let check = |v| {
        Package::select(
            &serde_json::from_value::<Vec<Asset>>(v).unwrap(),
            &version,
            LINUX,
        )
    };

    assert_eq!(check(json!([valid])).unwrap().size(), 200);
    assert!(check(json!([valid, valid])).is_none());

    for (field, value) in [
        ("size", json!(0)),
        ("size", json!(super::super::artifact::LIMIT + 1)),
        ("state", json!("open")),
        ("digest", json!("sha256:bad")),
        ("digest", json!(null)),
        ("name", json!("build.zip")),
    ] {
        let old = valid[field].take();
        valid[field] = value;
        assert!(check(json!([valid])).is_none(), "{field}");
        valid[field] = old;
    }

    Ok(())
}

#[test]
fn altered_archives_never_replace_the_launcher() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = tmp.path().join("launcher");
    let part = tmp.path().join("new.tar.gz");
    let mut bytes = tarball(b"payload")?;
    let package = release(LINUX, &bytes);

    fs::write(&target, b"original")?;
    bytes[0] ^= 1;
    fs::write(&part, bytes)?;
    assert!(install::replace(&package, &part, &target, |_| panic!("not verified")).is_err());
    assert_eq!(fs::read(target)?, b"original");

    Ok(())
}

#[test]
fn rollback_keeps_instance_files_and_releases_the_staging_directory() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = tmp.path().join("launcher");
    let part = tmp.path().join("new.tar.gz");
    let data = tmp.path().join("instance.json");

    fs::write(&target, b"old")?;
    fs::write(&data, b"settings")?;
    let bytes = tarball(b"replacement")?;
    fs::write(&part, &bytes)?;
    let package = release(LINUX, &bytes);
    assert!(
        install::replace(&package, &part, &target, |path| {
            assert_eq!(fs::read(path)?, b"replacement");
            anyhow::bail!("window failed")
        })
        .is_err()
    );
    assert_eq!(fs::read(&target)?, b"old");
    install::replace(&package, &part, &target, |_| Ok(()))?;
    assert_eq!(fs::read(target)?, b"replacement");
    assert_eq!(fs::read(data)?, b"settings");
    assert_eq!(fs::read_dir(tmp.path())?.count(), 3);

    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn child_must_signal_the_requested_version_or_rollback() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = tmp.path().join("launcher");
    let part = tmp.path().join("new.tar.gz");

    fs::write(&target, b"original")?;

    for (script, pass) in [
        ("#!/bin/sh\nexit 1\n", false),
        ("#!/bin/sh\necho BAMBOO_WINDOW_READY 0.1.0\n", false),
        (
            "#!/bin/sh\n[ \"$1\" = '--bamboo-update-started' ] || exit 1\necho \
                BAMBOO_WINDOW_READY 1.0.1\nexec sleep 1\n",
            true,
        ),
    ] {
        let bytes = tarball(script.as_bytes())?;
        fs::write(&part, &bytes)?;
        let package = release(LINUX, &bytes);
        let result = install::apply(&package, &part, &target);
        assert_eq!(result.is_ok(), pass, "{result:?}");
        assert_eq!(
            fs::read(&target)?,
            if pass { script.as_bytes() } else { b"original" }
        );
    }

    Ok(())
}

#[test]
fn windows_zip_extracts_only_the_expected_root_executable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["BambooLauncher.exe", "../other.exe", "extras/file"] {
        let file = dir.path().join("windows.zip");
        let mut zip = zip::ZipWriter::new(File::create(&file)?);
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(b"payload")?;
        zip.finish()?;
        let pkg = release(WINDOWS, &fs::read(&file)?);
        let candidate = dir.path().join("candidate");
        assert_eq!(
            pkg.extract(&file, &candidate).is_ok(),
            name == "BambooLauncher.exe"
        );

        if candidate.exists() {
            assert_eq!(fs::read(&candidate)?, b"payload");
            fs::remove_file(candidate)?;
        }
    }

    Ok(())
}

#[test]
fn a_verified_download_is_reused_and_cancel_does_not_discard_it() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let bytes = tarball(b"payload")?;
    let package = release(LINUX, &bytes);
    let path = tmp.path().join("archive.part");

    fs::write(&path, &bytes)?;
    let count = std::cell::Cell::new(0);
    let fetch = |transfer: &Transfer| {
        super::super::artifact::fetch(
            &path,
            "https://invalid.invalid/never-requested",
            package.size,
            &package.sha256,
            &transfer.0,
            |n| count.set(n),
        )
    };
    fetch(&Transfer::default())?;
    assert_eq!(count.get(), package.size);
    let cancelled = Transfer::default();
    cancelled.cancel();
    assert!(fetch(&cancelled).is_err());
    assert_eq!(fs::read(path)?, bytes);

    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run scripts/core/test-linux-update.sh with a verified release archive"]
fn linux_release_window_and_rollback() -> Result<()> {
    use std::os::unix::fs::MetadataExt;

    let root = PathBuf::from(std::env::var("BAMBOO_UPDATE_FIXTURE")?);
    let target = root.join("bamboo-launcher");
    let archive = root.join("release.tar.gz");
    let package = Package {
        version: std::env::var("BAMBOO_RELEASE_VERSION")?,
        platform: LINUX,
        size: fs::metadata(&archive)?.len(),
        sha256: std::env::var("BAMBOO_RELEASE_SHA256")?,
    };
    let data = bamboo_platform::data_dir()?.join("instances/instance-update/instance.json");
    ensure!(data.starts_with(&root));
    let before = fs::read(&data)?;
    let rollback = std::env::var_os("DISPLAY").is_none();
    if rollback {
        // Seed a real executable, then exercise rollback without a display server.
        package.extract(&archive, &target)?;
    }
    let original = fs::metadata(&target)?;
    let result = install::apply(&package, &archive, &target);
    let installed = fs::metadata(&target)?;
    if rollback {
        let error = result.unwrap_err();
        ensure!(
            error
                .chain()
                .any(|cause| cause.is::<std::sync::mpsc::RecvTimeoutError>()),
            "Expected the window handshake to fail: {error:#}"
        );
        eprintln!("Rollback: {error:#}");
        assert_eq!(original.ino(), installed.ino());
        assert_eq!(original.dev(), installed.dev());
    } else {
        result?;
        assert_ne!(original.ino(), installed.ino());
    }
    assert_eq!(fs::read(data)?, before);
    for entry in fs::read_dir(&root)? {
        assert!(
            !entry?
                .file_name()
                .as_encoded_bytes()
                .starts_with(b".bamboo-update-")
        );
    }
    Ok(())
}
