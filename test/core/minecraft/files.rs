use super::*;
use std::time::Duration;

#[test]
fn cached_files_are_verified_even_when_the_size_matches() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("client.jar");
    let spec = FileSpec::new(
        "client.jar".into(),
        "client.jar".into(),
        String::new(),
        hex::encode(Sha1::digest(b"cache-ok")),
        Some(8),
    );
    let control = Control::default();

    fs::write(&path, b"tampered")?;
    assert_eq!(spec.cached(&path, &control)?, None);
    assert!(spec.fetch(root.path(), &control, None).is_err());
    assert_eq!(fs::read(&path)?, b"tampered");

    fs::write(&path, b"cache-ok")?;
    spec.fetch(root.path(), &control, None)?;

    Ok(())
}

#[test]
fn batch_verification_ignores_bytes_left_by_a_previous_file() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("object");
    let control = Control::default();
    let mut buffer = [0; BUFFER_SIZE];
    let large = vec![0xa7; BUFFER_SIZE + 31];

    for bytes in [large.as_slice(), b"tiny", b""] {
        fs::write(&path, bytes)?;
        let spec = FileSpec::pack(
            "object".into(),
            "object".into(),
            vec!["https://cdn.modrinth.com/data/object".into()],
            hex::encode(Sha1::digest(bytes)),
            hex::encode(Sha512::digest(bytes)),
            bytes.len() as u64,
        )?;
        assert_eq!(
            spec.cached_with_buffer(&path, &control, Some(&mut buffer))?,
            Some(bytes.len() as u64),
        );
    }

    Ok(())
}

#[test]
fn modpack_reuse_preserves_the_manifest_checksums() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("instances/instance-source");
    fs::create_dir_all(source.join("game/mods"))?;
    fs::write(source.join("instance.json"), b"{}")?;
    let candidate = source.join("game/mods/source.jar");
    let bytes = b"verified";
    fs::write(&candidate, bytes)?;
    let control = Control::default();
    let staged = tempfile::tempdir()?;
    let target = staged.path().join("mods/target.jar");
    let mut spec = FileSpec::pack(
        "mods/target.jar".into(),
        "target.jar".into(),
        vec!["https://cdn.modrinth.com/data/file".into()],
        hex::encode(Sha1::digest(bytes)),
        "0".repeat(128),
        bytes.len() as u64,
    )?;

    // Keep this fixture offline even if a regression attempts to use a download.
    let DownloadSource::Pack { urls, .. } = &mut spec.source else {
        unreachable!()
    };

    urls.clear();
    LocalModFiles::attach(root.path(), None, [&mut spec], &control)?;
    assert!(spec.fetch(staged.path(), &control, None).is_err());
    assert!(!target.exists());

    let DownloadSource::Pack { sha512, .. } = &mut spec.source else {
        unreachable!()
    };

    *sha512 = hex::encode(Sha512::digest(bytes));
    spec.fetch(staged.path(), &control, None)?;
    assert_eq!(fs::read(target)?, bytes);

    Ok(())
}

#[test]
fn repair_replaces_only_the_target_and_only_after_verification() -> Result<()> {
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let root = tempfile::tempdir()?;
    let target = root.path().join("client.jar");
    let other = root.path().join("untouched.jar");

    fs::write(&other, b"healthy")?;

    for (payload, verified) in [(b"verified", true), (b"bad hash", false)] {
        fs::write(&target, b"tampered")?;
        let server = TcpListener::bind(("127.0.0.1", 0))?;
        let origin = Url::parse(&format!("http://{}/", server.local_addr()?))?;
        let spec = FileSpec::curseforge(
            "client.jar".into(),
            "client.jar".into(),
            origin.join("file")?.to_string(),
            hex::encode(Sha1::digest(b"verified")),
            8,
            CurseForgeAccess::Preview(origin),
        )?;

        server.set_nonblocking(true)?;
        let worker = std::thread::spawn(move || -> std::io::Result<()> {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                match server.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
                        let mut request = BufReader::new(&mut stream);
                        let mut line = String::new();

                        loop {
                            line.clear();

                            if request.read_line(&mut line)? == 0 || line == "\r\n" {
                                break;
                            }
                        }

                        stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n",
                        )?;
                        return stream.write_all(payload);
                    }
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(error) => return Err(error),
                }
            }
        });
        let before_replace = Cell::new(false);
        let result = spec.repair(root.path(), &Control::default(), &|event| {
            if matches!(event, TransferEvent::Verifying) {
                before_replace.set(fs::read(&target).is_ok_and(|bytes| bytes == b"tampered"));
            }
        });

        worker.join().expect("local download fixture panicked")?;
        assert!(before_replace.get());
        assert_eq!(result.is_ok(), verified, "{result:?}");
        assert_eq!(
            fs::read(&target)?,
            if verified { b"verified" } else { b"tampered" }
        );
        assert_eq!(fs::read(&other)?, b"healthy");
    }

    Ok(())
}

#[test]
fn modpack_checks_both_hashes_and_limits_redirect_hosts() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("file");
    let bytes = b"verified";

    fs::write(&path, bytes)?;
    let mut spec = FileSpec::pack(
        "file".into(),
        "file".into(),
        vec!["https://cdn.modrinth.com/data/file".into()],
        hex::encode(Sha1::digest(bytes)),
        hex::encode(Sha512::digest(bytes)),
        bytes.len() as u64,
    )?;
    let control = Control::default();
    assert_eq!(spec.cached(&path, &control)?, Some(bytes.len() as u64));

    if let DownloadSource::Pack { sha512, .. } = &mut spec.source {
        *sha512 = "0".repeat(128);
    }

    assert_eq!(spec.cached(&path, &control)?, None);

    let release_asset = Url::parse("https://release-assets.githubusercontent.com/test")?;
    assert!(!pack_host(&release_asset, false));
    assert!(pack_host(&release_asset, true));
    assert!(!pack_host(
        &Url::parse("https://cdn.modrinth.com@example.com/test")?,
        true
    ));
    assert!(!pack_host(
        &Url::parse("https://cdn.modrinth.com:8080/test")?,
        true
    ));

    Ok(())
}

#[test]
fn curseforge_authorizes_only_expected_download_origins() -> Result<()> {
    let official = CurseForgeAccess::Official(HeaderValue::from_static("test"));
    let preview = CurseForgeAccess::Preview(Url::parse("http://127.0.0.1:8913/v1/")?);
    let cdn = Url::parse("https://edge.forgecdn.net/files/1/2/test.zip")?;
    let local = Url::parse("http://127.0.0.1:8913/blobs/1")?;

    assert!(official.allows_download(&cdn));
    assert!(official.key().is_some());
    assert!(!official.allows_download(&local));
    assert!(!official.allows_download(&Url::parse("https://edge.forgecdn.net.example.com/")?));
    assert!(preview.allows_download(&local));
    assert!(preview.key().is_none());
    assert!(!preview.allows_download(&cdn));
    assert!(!preview.allows_download(&Url::parse("http://127.0.0.1:8914/blobs/1")?));

    Ok(())
}

#[test]
fn overlapping_installs_share_one_transfer_and_publish_independent_files() -> Result<()> {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        thread,
        time::Instant,
    };
    let root = tempfile::tempdir()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let origin = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
    let digest = hex::encode(Sha1::digest(b"shared-value"));
    let spec = FileSpec::curseforge(
        "mod.jar".into(),
        "mod.jar".into(),
        origin.join("mod.jar")?.to_string(),
        digest.clone(),
        12,
        CurseForgeAccess::Preview(origin),
    )?;
    let observer = transfer::Flight::new(format!("{digest}--12"));
    let server = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = listener.accept()?;
        let mut reader = BufReader::new(&socket);
        let mut line = String::new();

        loop {
            line.clear();

            if reader.read_line(&mut line)? == 0 || line == "\r\n" {
                break;
            }
        }

        let limit = Instant::now() + Duration::from_secs(5);
        while Arc::strong_count(&observer.published) < 3 {
            ensure!(
                Instant::now() < limit,
                "second installer did not join the transfer"
            );
            thread::sleep(Duration::from_millis(2));
        }

        socket.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\nshared-value",
        )?;

        Ok(())
    });
    let first = root.path().join("first");
    let second = root.path().join("second");
    let a = Control::default();
    let b = Control::default();

    transfer::run(async {
        futures_util::try_join!(
            spec.fetch_ready(&first, &a, 0, None, None),
            spec.fetch_ready(&second, &b, 0, None, None)
        )?;
        Ok(())
    })?;
    server.join().unwrap()?;
    assert_eq!((a.snapshot().files, b.snapshot().files), (1, 1));
    fs::write(first.join("mod.jar"), b"changed")?;
    assert_eq!(fs::read(second.join("mod.jar"))?, b"shared-value");

    Ok(())
}

#[test]
fn mixed_batch_counts_hits_and_only_fetches_missing_or_corrupt_files() -> Result<()> {
    use std::{io::BufRead, net::TcpListener, thread};
    let root = tempfile::tempdir()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let origin = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
    let mut specs = Vec::new();

    for i in 0..70 {
        let name = format!("{i}.jar");
        let data = format!("file-{i:02}");
        specs.push(FileSpec::curseforge(
            name.clone().into(),
            name.clone(),
            origin.join(&name)?.into(),
            hex::encode(Sha1::digest(data.as_bytes())),
            data.len() as u64,
            CurseForgeAccess::Preview(origin.clone()),
        )?);

        if i != 45 {
            fs::write(
                root.path().join(name),
                if i == 9 { "corrupt" } else { data.as_str() },
            )?;
        }
    }

    let server = thread::spawn(move || -> Result<Vec<String>> {
        let mut paths = Vec::new();
        let until = std::time::Instant::now() + Duration::from_secs(5);

        while paths.len() < 2 {
            let mut socket = match listener.accept() {
                Ok((s, _)) => s,
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < until =>
                {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let reader = io::BufReader::new(&socket);
            let mut lines = reader.lines();
            let line = lines.next().unwrap()?;
            let path = line.split_whitespace().nth(1).unwrap();

            for line in lines {
                if line?.is_empty() {
                    break;
                }
            }

            let i = path
                .trim_start_matches('/')
                .trim_end_matches(".jar")
                .parse::<usize>()?;
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nfile-{i:02}"
            )?;
            paths.push(path.to_owned());
        }

        paths.sort();

        Ok(paths)
    });
    let control = Control::default();
    super::super::download::batch(root.path(), &control, &specs)?;
    assert_eq!(server.join().unwrap()?, ["/45.jar", "/9.jar"]);
    assert_eq!(
        (control.snapshot().files, control.snapshot().bytes),
        (70, 490)
    );
    assert_eq!(fs::read(root.path().join("9.jar"))?, b"file-09");

    Ok(())
}

#[test]
fn mojang_client_and_mirrors_can_probe_parallel_ranges() {
    use bamboo_download::{Endpoint, Policy};

    for (url, policy, probe) in [
        (
            "https://piston-data.mojang.com/v1/objects/digest/client.jar",
            Policy::Source(&Repository::Official),
            true,
        ),
        (
            "https://bmclapi2.bangbang93.com/v1/objects/digest/client.jar",
            Policy::Source(&Repository::Mirror),
            true,
        ),
        (
            "https://libraries.minecraft.net/example.jar",
            Policy::Source(&Repository::Official),
            true,
        ),
    ] {
        assert_eq!(
            Endpoint {
                url,
                policy,
                sample: Default::default()
            }
            .probe_ranges(),
            probe
        );
    }
}

#[test]
fn cross_origin_ranges_require_auto_and_a_second_eligible_origin() -> Result<()> {
    use crate::minecraft::settings::GameDownloadSource;
    let client_size = Some(28 * 1024 * 1024);
    let file = FileSpec::new(
        "26.4.1.jar".into(),
        "26.4.1.jar".into(),
        "https://piston-data.mojang.com/v1/objects/digest/client.jar".into(),
        "1".repeat(40),
        client_size,
    );
    assert!(transfer::archive(&file.path, client_size, true));
    assert!(transfer::archive(&file.path, client_size, false));
    assert!(transfer::archive(
        Path::new("assets/objects/ab/abcdef0123456789"),
        Some(8 * 1024 * 1024),
        false,
    ));
    assert!(!transfer::archive(
        Path::new("versions/1.21/1.21.json"),
        Some(8 * 1024 * 1024),
        false,
    ));
    assert!(!transfer::archive(&file.path, Some(1024), true));

    for mode in [
        GameDownloadSource::Official,
        GameDownloadSource::Bmclapi,
        GameDownloadSource::Auto,
    ] {
        let control = Control::with_source(mode);
        assert_eq!(
            range_peer(&file.endpoints(&control), &control).is_some(),
            mode == GameDownloadSource::Auto
        );
    }

    let control = Control::with_source(GameDownloadSource::Auto);
    let mut urls = vec![
        (
            "https://cdn.modrinth.com/a".to_owned(),
            transfer::Policy::Verified,
            1,
            None,
        ),
        (
            "https://cdn.modrinth.com/b".to_owned(),
            transfer::Policy::Verified,
            1,
            None,
        ),
    ];
    assert!(range_peer(&urls, &control).is_none());
    urls.push((
        "https://github.com/data".to_owned(),
        transfer::Policy::Verified,
        1,
        None,
    ));
    assert_eq!(
        range_peer(&urls, &control).unwrap().0,
        "https://github.com/data"
    );

    Ok(())
}

#[test]
fn equal_size_assets_follow_hash_order_and_keep_the_first_alias() -> Result<()> {
    let low = format!("aa{:038x}", 1);
    let high = format!("aa{:038x}", 2);
    let index = serde_json::from_value(serde_json::json!({
        "objects": {
            "a": {"hash": high.to_uppercase(), "size": 7},
            "b": {"hash": low, "size": 7},
            "c": {"hash": high, "size": 7}
        }
    }))?;

    let ordered = crate::minecraft::asset_files(&index)?;
    let entries: Vec<_> = ordered
        .iter()
        .map(|f| (&f.sha1, f.label.as_str()))
        .collect();
    assert_eq!(entries, [(&low, "b"), (&high, "a")]);
    assert_eq!(ordered[1].path, Path::new("assets/objects/aa").join(high));
    Ok(())
}

#[test]
fn asset_files_interleaves_large_and_small_with_a_small_only_tail() -> Result<()> {
    let mut objects = serde_json::Map::new();
    for i in 0..12 {
        objects.insert(
            format!("music/{i:02}.ogg"),
            serde_json::json!({
                "hash": format!("{:040x}", i + 1),
                "size": 1024 * 1024 + i as u64 * 100_000,
            }),
        );
    }

    for i in 0..100 {
        objects.insert(
            format!("sound/{i:03}.ogg"),
            serde_json::json!({
                "hash": format!("{:040x}", 1000 + i),
                "size": 8192 + i as u64,
            }),
        );
    }

    let index: crate::minecraft::manifest::AssetIndex =
        serde_json::from_value(serde_json::json!({ "objects": objects }))?;
    let ordered = crate::minecraft::asset_files(&index)?;
    assert_eq!(ordered.len(), 112);

    // First 4 entries are the largest files to saturate bandwidth at T=0.
    assert!(ordered[..4].iter().all(|s| s.size.unwrap() >= 1024 * 1024));

    // Remaining large files are interleaved across the body, not bunched at front or end.
    let large_positions: Vec<usize> = ordered
        .iter()
        .enumerate()
        .filter(|(_, s)| s.size.unwrap() >= 256 * 1024)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(large_positions.len(), 12);
    assert!(large_positions[4] > 4);
    assert!(*large_positions.last().unwrap() < ordered.len() - 8);

    // Final tail is strictly small files so no big asset stalls at 99%.
    assert!(
        ordered[ordered.len() - 8..]
            .iter()
            .all(|s| s.size.unwrap() < 256 * 1024)
    );

    Ok(())
}
