use super::*;
use std::process::Command;

fn ticket(root: &Path, name: &str) -> Control {
    Control {
        download_cache: Some(root.join("tickets").join(name)),
        runtime_cache: Some(RuntimeCache::new(root.join("minecraft"))),
        objects: Some(transfer::ObjectCache::new(root.join("objects"))),
        ..Control::default()
    }
}

fn spec(url: &str, data: &[u8]) -> Result<FileSpec> {
    Ok(FileSpec::verified_url(
        "mod.jar".into(),
        Url::parse(url)?,
        hex::encode(Sha1::digest(data)),
        data.len() as u64,
    ))
}

#[test]
fn a_completed_object_survives_process_exit_and_ticket_cleanup() -> Result<()> {
    const CHILD: &str = "BAMBOO_TEST_OBJECT_DIR";

    if let Some(root) = std::env::var_os(CHILD) {
        let root = Path::new(&root);
        let control = ticket(root, "first");
        let (url, server) = transfer::serve(vec![transfer::OK.replace("abc", "one")]);

        spec(&url, b"one")?.fetch(&root.join("one"), &control, None)?;
        assert_eq!(server.join().unwrap().len(), 1);

        // No normal job teardown or in-memory Flight may be required to reuse it.
        std::process::exit(23);
    }

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let status = Command::new(std::env::current_exe()?)
        .env(CHILD, root)
        .args([
            "--exact",
            "minecraft::files::object_cache::\
            a_completed_object_survives_process_exit_and_ticket_cleanup",
        ])
        .status()?;

    assert_eq!(status.code(), Some(23));
    fs::remove_dir_all(root.join("tickets"))?;
    fs::write(root.join("one/mod.jar"), b"mod")?;
    let mut offline = spec("http://127.0.0.1:1/offline", b"one")?;
    offline.path = "different.jar".into();
    offline.source = DownloadSource::Official(String::new());
    offline.fetch(&root.join("two"), &ticket(root, "second"), None)?;
    assert_eq!(fs::read(root.join("two/different.jar"))?, b"one");

    Ok(())
}

#[test]
fn corrupt_entry_is_repaired_and_cannot_overwrite_the_target() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let control = ticket(root, "first");
    let (url, server) = transfer::serve(vec![transfer::OK.replace("abc", "fix")]);
    let mut file = spec(&url, b"fix")?;

    fs::create_dir(root.join("objects"))?;
    let cached = root.join("objects").join(&file.sha1);
    fs::write(&cached, b"xyz")?;
    fs::write(root.join("mod.jar"), b"prior")?;
    let good = file.source.clone();
    file.source = DownloadSource::Official(String::new());
    assert!(file.fetch(root, &control, None).is_err());
    assert_eq!(fs::read(root.join("mod.jar"))?, b"prior");
    file.source = good;
    file.fetch(root, &control, None)?;
    assert_eq!(server.join().unwrap().len(), 1);
    assert_eq!(fs::read(cached)?, b"fix");
    assert_eq!(fs::read(root.join("mod.jar"))?, b"fix");

    Ok(())
}

#[test]
fn pack_hit_requires_size_and_both_hashes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let control = ticket(root, "pack");
    let strong = hex::encode(Sha512::digest(b"abc"));

    fs::create_dir(root.join("objects"))?;
    fs::write(root.join("objects").join(&strong), b"abc")?;
    let mut file = FileSpec::pack(
        "mod.jar".into(),
        "sample".into(),
        vec!["https://cdn.modrinth.com/item".into()],
        "0".repeat(40),
        strong,
        3,
    )?;

    if let DownloadSource::Pack { urls, .. } = &mut file.source {
        urls.clear();
    }

    assert!(file.fetch(root, &control, None).is_err());
    file.sha1 = hex::encode(Sha1::digest(b"abc"));
    file.size = Some(4);
    assert!(file.fetch(root, &control, None).is_err());
    assert!(!root.join("mod.jar").exists());
    file.size = Some(3);
    file.fetch(root, &control, None)?;
    assert_eq!(fs::read(root.join("mod.jar"))?, b"abc");

    Ok(())
}

#[test]
fn shared_runtime_skips_objects_and_unavailable_cache_is_optional() -> Result<()> {
    for runtime in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();

        let target = if runtime {
            root.join("minecraft")
        } else {
            root.join("instance")
        };

        if !runtime {
            fs::write(root.join("objects"), b"occupied")?;
        }

        let (url, server) = transfer::serve(vec![transfer::OK.replace("abc", "run")]);
        spec(&url, b"run")?.fetch(&target, &ticket(root, "job"), None)?;
        assert_eq!(server.join().unwrap().len(), 1);
        assert_eq!(fs::read(target.join("mod.jar"))?, b"run");
        assert!(!root.join("objects").is_dir());
    }

    Ok(())
}

#[test]
fn concurrent_tickets_share_one_verified_download() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (url, server) = transfer::serve(vec![transfer::OK.replace("abc", "two")]);
    let file = spec(&url, b"two")?;
    let (one, two) = (ticket(root, "one"), ticket(root, "two"));
    let (a, b) = (root.join("one"), root.join("two"));

    transfer::run(async {
        tokio::try_join!(
            file.fetch_with(&a, &one, Transfer::Silent, true, None, None),
            file.fetch_with(&b, &two, Transfer::Silent, true, None, None),
        )?;
        Ok(())
    })?;
    assert_eq!(server.join().unwrap().len(), 1);
    fs::write(a.join("mod.jar"), b"bad")?;
    assert_eq!(fs::read(b.join("mod.jar"))?, b"two");
    assert_eq!(fs::read(root.join("objects").join(&file.sha1))?, b"two");

    Ok(())
}

#[test]
fn a_queued_runtime_miss_rechecks_the_target_after_the_first_ticket_exits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let runtime = root.join("minecraft");
    let target = runtime.join("mod.jar");
    let first = ticket(root, "first");
    let queued = ticket(root, "queued");
    let (url, server) = transfer::serve(vec![transfer::OK.replace("abc", "que")]);
    let mut file = spec(&url, b"que")?;
    assert_eq!(file.cached(&target, &queued)?, None);

    crate::download::batch(&runtime, &first, std::slice::from_ref(&file))?;
    drop(first);
    assert_eq!(server.join().unwrap().len(), 1);

    // The queued job has no network fallback and no live Flight or object cache hit.
    file.source = DownloadSource::Official(String::new());
    transfer::run(file.fetch_ready(&runtime, &queued, 0, None, None))?;
    assert_eq!(fs::read(&target)?, b"que");
    assert_eq!((queued.snapshot().files, queued.snapshot().bytes), (1, 3));
    assert!(!root.join("objects").exists());

    file.source = DownloadSource::Pack {
        urls: Vec::new(),
        sha512: hex::encode(Sha512::digest(b"bad")),
    };
    assert!(transfer::run(file.fetch_ready(&runtime, &queued, 1, None, None)).is_err());
    assert_eq!(fs::read(target)?, b"que");
    assert_eq!(queued.snapshot().files, 1);

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_waiter_keeps_a_valid_target_but_replaces_a_symlink_with_a_private_copy() -> Result<()> {
    use std::os::unix::{fs::MetadataExt as _, fs::symlink};

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let target = root.join("mod.jar");
    let file = spec("http://127.0.0.1:1/offline", b"verified runtime")?;
    let flight = transfer::Flight::new(format!("{}--{}", file.sha1, file.size.unwrap()));
    let control = Control::default();
    fs::write(&target, b"verified runtime")?;
    let original = File::open(&target)?;
    *flight.published.try_lock().unwrap() = Some(original.try_clone()?);

    transfer::run(file.fetch_ready(root, &control, 0, None, None))?;
    assert_eq!(fs::metadata(&target)?.ino(), original.metadata()?.ino());

    let external = root.join("external.jar");
    fs::rename(&target, &external)?;
    symlink(&external, &target)?;
    transfer::run(file.fetch_ready(root, &control, 1, None, None))?;
    assert!(target.symlink_metadata()?.is_file());
    assert_ne!(fs::metadata(&target)?.ino(), original.metadata()?.ino());
    assert_eq!(fs::read(&target)?, b"verified runtime");
    fs::write(&target, b"edited")?;
    assert_eq!(fs::read(external)?, b"verified runtime");

    Ok(())
}

#[test]
#[ignore = "paired loopback installs with separate destinations and tickets"]
fn object_cache_benchmark() -> Result<()> {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::{Duration, Instant},
    };
    const COUNT: usize = 32;
    const SIZE: usize = 64 * 1024;

    for round in 0..7 {
        for enabled in [round % 2 == 0, round % 2 != 0] {
            let temp = tempfile::tempdir()?;
            let root = temp.path();

            for install in ["first", "second"] {
                let listener = TcpListener::bind("127.0.0.1:0")?;
                let addr = listener.local_addr()?;
                let files: Vec<_> = (0..COUNT)
                    .map(|i| {
                        let mut file = spec(&format!("http://{addr}/{i}"), &vec![i as u8; SIZE])?;
                        file.path = format!("{i}.jar").into();
                        Ok::<_, anyhow::Error>(file)
                    })
                    .collect::<Result<_>>()?;
                let warm = enabled && install == "second";
                let server = std::thread::spawn(move || -> Result<usize> {
                    if warm {
                        // No origin at all during a cache-only installation.
                        return Ok(0);
                    }

                    for _ in 0..COUNT {
                        let mut stream = BufReader::new(listener.accept()?.0);
                        let mut line = String::new();
                        stream.read_line(&mut line)?;
                        let i: u8 = line.split_ascii_whitespace().nth(1).unwrap()[1..].parse()?;
                        for line in (&mut stream).lines() {
                            if line?.is_empty() {
                                break;
                            }
                        }

                        std::thread::sleep(Duration::from_millis(1));
                        let mut socket = stream.into_inner();
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n"
                        )?;
                        socket.write_all(&vec![i; SIZE])?;
                    }

                    Ok(COUNT)
                });
                let mut control = ticket(root, install);

                if !enabled {
                    control.objects = None;
                }

                let target = root.join(install);
                let start = Instant::now();
                crate::minecraft::download::batch(&target, &control, &files)?;

                if let Some(cache) = &control.objects {
                    cache.finish();
                }

                let elapsed = start.elapsed();
                let requests = server.join().unwrap()?;

                for file in &files {
                    assert_eq!(
                        file.cached(&target.join(&file.path), &control)?,
                        Some(SIZE as u64)
                    );
                }

                fs::remove_dir_all(root.join("tickets")).or_else(|error| {
                    if error.kind() == io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(error)
                    }
                })?;
                fs::remove_dir_all(target)?;
                eprintln!(
                    "objects {install} enabled={enabled} us={} requests={requests} bytes={}",
                    elapsed.as_micros(),
                    requests * SIZE
                );
            }
        }
    }

    Ok(())
}
