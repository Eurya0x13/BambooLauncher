use std::{
    io::{BufRead as _, BufReader, Write as _},
    net::TcpListener,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use sha1::{Digest as _, Sha1};
use url::Url;

use super::*;

#[test]
fn owned_batches_preserve_limits_order_and_storage() {
    let root = Path::new("cache");
    let limit = 8 * 1024 * 1024;
    let sizes = [
        Some(0),
        None,
        Some(0),
        Some(1),
        Some(u64::MAX),
        Some(0),
        Some(limit - 1),
        Some(1),
        Some(0),
        Some(1),
    ];
    let files: Vec<_> = sizes
        .into_iter()
        .enumerate()
        .map(|(i, size)| {
            FileSpec::new(
                i.to_string().into(),
                format!("asset {i}"),
                String::new(),
                String::new(),
                size,
            )
        })
        .collect();
    let labels: Vec<_> = files.iter().map(|file| file.label.as_ptr()).collect();
    let batches: Vec<_> = owned_batches(root, Some(Stage::Assets), files).collect();
    let lengths: Vec<_> = batches.iter().map(|batch| batch.specs.len()).collect();
    assert_eq!(lengths, [3, 1, 2, 3, 1]);
    for (i, file) in batches.iter().flat_map(|batch| &batch.specs).enumerate() {
        assert_eq!(file.label.as_ptr(), labels[i]);
        assert_eq!(file.size, sizes[i]);
    }

    let empty = FileSpec::new(
        "empty".into(),
        String::new(),
        String::new(),
        String::new(),
        Some(0),
    );
    let mut split = owned_batches(root, None, vec![empty; 65]);
    assert_eq!(split.next().unwrap().specs.len(), 64);
    assert_eq!(split.next().unwrap().specs.len(), 1);
    assert!(split.next().is_none());
    assert!(owned_batches(root, None, Vec::new()).next().is_none());
}

#[test]
fn launch_asset_repair_fetches_a_second_object_before_the_first_response() -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let address = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let server = std::thread::spawn(move || -> Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut requests = Vec::new();

        // Keep each response pending until the other missing object is requested.
        while requests.len() < 2 {
            anyhow::ensure!(std::time::Instant::now() < deadline, "repairs ran serially");
            let (socket, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut reader = BufReader::new(socket);
            let mut request = String::new();
            reader.read_line(&mut request)?;
            let body = match request.split_ascii_whitespace().nth(1) {
                Some("/missing") => b"missing".as_slice(),
                Some("/corrupt") => b"correct".as_slice(),
                _ => anyhow::bail!("unexpected request {request:?}"),
            };

            for line in (&mut reader).lines() {
                if line?.is_empty() {
                    break;
                }
            }

            requests.push((reader.into_inner(), body));
        }

        for (mut socket, body) in requests {
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )?;
            socket.write_all(body)?;
        }

        Ok(())
    });

    let root = tempfile::tempdir()?;
    let spec = |name: &str, bytes: &[u8]| -> Result<FileSpec> {
        Ok(FileSpec::verified_url(
            name.to_owned(),
            Url::parse(&format!("http://{address}/{name}"))?,
            hex::encode(Sha1::digest(bytes)),
            bytes.len() as u64,
        ))
    };
    let cached = spec("cached", b"cached")?;
    let corrupt = spec("corrupt", b"correct")?;
    let missing = spec("missing", b"missing")?;

    fs::write(root.path().join(&cached.path), b"cached")?;
    fs::write(root.path().join(&corrupt.path), b"damaged")?;
    let control = Control::default();
    repair_batch(
        root.path(),
        &control,
        Stage::Assets,
        std::slice::from_ref(&corrupt),
        false,
        |_| {},
    )?;
    assert_eq!(fs::read(root.path().join(&corrupt.path))?, b"damaged");

    let specs = [missing, corrupt, cached];
    let mut completed = 0;
    let result = repair_batch(root.path(), &control, Stage::Assets, &specs, true, |p| {
        assert!(p.files >= completed && p.files <= specs.len());
        completed = p.files;
    });

    server.join().unwrap()?;
    result?;
    assert_eq!(completed, specs.len());

    for spec in specs {
        assert!(
            spec.cached(&root.path().join(&spec.path), &control)?
                .is_some()
        );
    }

    Ok(())
}

#[test]
fn launch_asset_batch_failure_does_not_look_like_user_cancellation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let control = Control::default();
    let bad = FileSpec::new(
        "invalid".into(),
        "invalid".into(),
        String::new(),
        String::new(),
        Some(0),
    );
    let result = repair_batch(root.path(), &control, Stage::Assets, &[bad], true, |_| {});

    assert!(format!("{:#}", result.unwrap_err()).contains("SHA-1"));
    control.check_cancelled()?;
    assert!(!root.path().join("invalid").exists());

    Ok(())
}

#[test]
fn independent_files_and_processors_do_not_wait_for_the_index() -> Result<()> {
    const INDEX: &[u8] = br#"{"objects":{}}"#;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let address = listener.local_addr()?;
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let server_gate = gate.clone();
    let server = std::thread::spawn(move || -> Result<()> {
        listener.set_nonblocking(true)?;

        std::thread::scope(|scope| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut workers = Vec::new();

            for _ in 0..4 {
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            anyhow::ensure!(
                                std::time::Instant::now() < deadline,
                                "missing ready request"
                            );
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(e) => return Err(e.into()),
                    }
                };
                let gate = &server_gate;
                workers.push(scope.spawn(move || -> Result<()> {
                    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
                    let mut request = BufReader::new(&socket);
                    let mut method = String::new();
                    request.read_line(&mut method)?;

                    loop {
                        let mut line = String::new();
                        if request.read_line(&mut line)? == 0 || line == "\r\n" {
                            break;
                        }
                    }

                    let path = method
                        .split_ascii_whitespace()
                        .nth(1)
                        .context("missing path")?;
                    let bytes = match path {
                        "/index" => {
                            let (lock, cv) = &**gate;
                            let (released, _) = cv
                                .wait_timeout_while(
                                    lock.lock().unwrap(),
                                    Duration::from_secs(3),
                                    |ready| !*ready,
                                )
                                .unwrap();
                            anyhow::ensure!(
                                *released,
                                "index incorrectly blocked independent work"
                            );
                            INDEX
                        }
                        "/client" => b"client",
                        "/dep" => b"library",
                        "/pack" => b"pack",
                        value => anyhow::bail!("unexpected endpoint {value}"),
                    };
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        bytes.len()
                    )?;
                    socket.write_all(bytes)?;

                    Ok(())
                }));
            }

            for worker in workers {
                worker.join().unwrap()?;
            }

            Ok(())
        })
    });

    let workspace = tempfile::tempdir()?;
    let pack = workspace.path().join("pack");
    let spec = |name: &str, bytes: &[u8]| -> Result<FileSpec> {
        Ok(FileSpec::verified_url(
            name.to_owned(),
            Url::parse(&format!("http://{address}/{name}"))?,
            hex::encode(Sha1::digest(bytes)),
            bytes.len() as u64,
        ))
    };
    let client = [spec("client", b"client")?];
    let pack_files = [spec("pack", b"pack")?];
    let index = spec("index", INDEX)?;
    let groups = [
        Group {
            root: workspace.path(),
            stage: Stage::Client,
            files: &client,
        },
        Group {
            root: &pack,
            stage: Stage::PackFiles,
            files: &pack_files,
        },
    ];
    let control = Control::default();

    install(
        workspace.path(),
        &index,
        &groups,
        true,
        true,
        &control,
        |dependencies| {
            #[cfg(not(target_os = "android"))]
            runtime_ready(&control);
            dependencies.discovered(&[spec("dep", b"library")?], &[])?;
            require(&control, Path::new("client"))?;
            require(&control, Path::new("dep"))?;
            assert_eq!(std::fs::read(workspace.path().join("client"))?, b"client");
            assert_eq!(std::fs::read(workspace.path().join("dep"))?, b"library");
            assert!(!workspace.path().join("index").exists());
            *gate.0.lock().unwrap() = true;
            gate.1.notify_all();
            control.phase_finished(Stage::Processors);

            Ok(())
        },
    )?;
    server.join().unwrap()?;
    assert_eq!(std::fs::read(pack.join("pack"))?, b"pack");
    let progress = control.snapshot();
    assert_eq!((progress.files, progress.total_files), (3, 3));
    assert_eq!(progress.bytes, progress.total_bytes);
    assert!(control.progress.lock().unwrap().pending.is_empty());

    Ok(())
}

// Exercise the real cache, scheduler, HTTP client, integrity checks and publication.
// Keep both origins local. Only the first one withholds its first response.
#[test]
#[ignore = "loopback performance comparison, run alone with --nocapture"]
fn download_pipeline_benchmark() -> Result<()> {
    use std::time::Instant;

    for slow in [false, true] {
        let root = tempfile::tempdir()?;
        let primary = TcpListener::bind("127.0.0.1:0")?;
        let secondary = TcpListener::bind("127.0.0.1:0")?;
        let mut files = Vec::new();
        let count = if slow { 48 } else { 256 };

        for i in 0..=count {
            let addr = if i == count {
                secondary.local_addr()?
            } else {
                primary.local_addr()?
            };

            files.push(FileSpec::verified_url(
                format!("{i}"),
                Url::parse(&format!("http://{addr}/{i}"))?,
                hex::encode(Sha1::digest(i.to_string())),
                i.to_string().len() as u64,
            ));
        }

        let serve = |listener: TcpListener, n, delay| {
            std::thread::spawn(move || -> Result<Instant> {
                let mut first = None;
                for _ in 0..n {
                    let (stream, _) = listener.accept()?;
                    let mut lines = BufReader::new(stream);
                    let mut request = String::new();

                    lines.read_line(&mut request)?;
                    let body = request
                        .split_ascii_whitespace()
                        .nth(1)
                        .unwrap()
                        .trim_start_matches('/');

                    for line in (&mut lines).lines() {
                        if line?.is_empty() {
                            break;
                        }
                    }

                    if first.is_none() {
                        first = Some(Instant::now());

                        if delay {
                            std::thread::sleep(Duration::from_millis(150));
                        }
                    }

                    write!(
                        lines.into_inner(),
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )?;
                }

                Ok(first.unwrap())
            })
        };
        let a = serve(primary, count, slow);
        let b = serve(secondary, 1, false);
        let start = Instant::now();

        batch(root.path(), &Control::default(), &files)?;
        let elapsed = start.elapsed();
        let first = a.join().unwrap()?;
        let other = b.join().unwrap()?;
        let warm_start = Instant::now();

        batch(root.path(), &Control::default(), &files)?;
        let warm = warm_start.elapsed();
        for (i, spec) in files.iter().enumerate() {
            assert_eq!(
                std::fs::read(root.path().join(&spec.path))?,
                i.to_string().as_bytes()
            );
        }

        eprintln!(
            "pipeline slow={slow} total_us={} other_us={} warm_us={}",
            elapsed.as_micros(),
            other.saturating_duration_since(first).as_micros(),
            warm.as_micros()
        );
    }

    Ok(())
}

#[test]
fn cooling_objects_leave_room_for_healthy_files_in_the_same_batch() -> Result<()> {
    use bamboo_download::{OK, note, serve};
    use reqwest::StatusCode;
    use sha1::{Digest as _, Sha1};

    const HEALTHY: &str = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nxyz";
    let (cold, cold_server) = serve(vec![OK]);
    let (healthy, healthy_server) = serve(vec![HEALTHY]);
    let cold = Url::parse(&cold)?;
    let healthy = Url::parse(&healthy)?;

    note(&cold, StatusCode::TOO_MANY_REQUESTS, "1");

    let root = tempfile::tempdir()?;
    const COOLING: usize = transfer::WINDOW + 8;
    let mut files = (0..COOLING)
        .map(|i| {
            FileSpec::verified_url(
                format!("duplicate-{i}"),
                cold.clone(),
                hex::encode(Sha1::digest(b"abc")),
                3,
            )
        })
        .collect::<Vec<_>>();
    files.push(FileSpec::verified_url(
        "healthy".into(),
        healthy,
        hex::encode(Sha1::digest(b"xyz")),
        3,
    ));
    let control = Control::default();
    batch(root.path(), &control, &files)?;
    let snapshot = control.snapshot();
    assert_eq!(snapshot.files, COOLING + 1);
    assert_eq!(snapshot.bytes, 3 * (COOLING as u64 + 1));

    for i in 0..COOLING {
        assert_eq!(
            std::fs::read(root.path().join(format!("duplicate-{i}")))?,
            b"abc"
        );
    }

    assert_eq!(std::fs::read(root.path().join("healthy"))?, b"xyz");

    // Only the owner of the content lock sends a request. The copies consume
    // its validated file after the deadline.
    let cold = cold_server.join().unwrap();
    let healthy = healthy_server.join().unwrap();
    assert!(healthy[0].at < cold[0].at);

    Ok(())
}

// One slow library, one cached processor dependency and a bounded stand-in for
// the processor. Measure when the processor starts AND when installation returns.
#[test]
#[ignore = "loopback installation graph comparison, run alone with --nocapture"]
fn install_graph_benchmark() -> Result<()> {
    use std::time::Instant;

    for required in [true, false] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let spec = |name: &str, bytes: &[u8]| -> Result<FileSpec> {
            Ok(FileSpec::verified_url(
                name.to_owned(),
                Url::parse(&format!("http://{addr}/{name}"))?,
                hex::encode(Sha1::digest(bytes)),
                bytes.len() as u64,
            ))
        };
        let index = spec("index", br#"{"objects":{}}"#)?;
        let client = spec("client", b"client")?;
        let tool = spec("tool", b"tool")?;
        let slow = spec("library", b"library")?;

        fs::write(root.join("index"), br#"{"objects":{}}"#)?;
        fs::write(root.join("client"), b"client")?;
        fs::write(root.join("tool"), b"tool")?;
        let server = std::thread::spawn(move || -> Result<()> {
            let (mut socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut request = BufReader::new(&socket).lines();
            assert!(request.next().unwrap()?.starts_with("GET /library "));

            for line in request {
                if line?.is_empty() {
                    break;
                }
            }

            std::thread::sleep(Duration::from_millis(120));
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nlibrary"
            )?;

            Ok(())
        });
        let control = Control::default();
        let start = Instant::now();
        let processor_started = install(
            root,
            &index,
            &[Group {
                root,
                stage: Stage::Client,
                files: &[client],
            }],
            true,
            true,
            &control,
            |dependencies| {
                #[cfg(not(target_os = "android"))]
                runtime_ready(&control);
                dependencies.discovered(&[slow], &[tool])?;
                require(&control, Path::new("client"))?;
                require(&control, Path::new("tool"))?;

                if required {
                    require(&control, Path::new("library"))?;
                }

                let began = start.elapsed();
                assert_eq!(fs::read(root.join("tool"))?, b"tool");
                assert_eq!(fs::read(root.join("client"))?, b"client");

                if required {
                    assert_eq!(fs::read(root.join("library"))?, b"library");
                }

                std::thread::sleep(Duration::from_millis(70));
                control.phase_finished(Stage::Processors);

                Ok(began)
            },
        )?;
        let elapsed = start.elapsed();

        server.join().unwrap()?;
        assert_eq!(fs::read(root.join("library"))?, b"library");
        assert_eq!(control.snapshot().files, 3);
        eprintln!(
            "graph required={required} start_us={} total_us={}",
            processor_started.as_micros(),
            elapsed.as_micros()
        );
    }

    Ok(())
}

fn cached_input(root: &Path, name: &str, bytes: &[u8]) -> Result<FileSpec> {
    fs::write(root.join(name), bytes)?;

    Ok(FileSpec::verified_url(
        name.to_owned(),
        Url::parse("http://127.0.0.1:1/unused")?,
        hex::encode(Sha1::digest(bytes)),
        bytes.len() as u64,
    ))
}

#[test]
fn installing_an_index_counts_verified_asset_aliases_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let data = b"shared asset";
    let hash = hex::encode(Sha1::digest(data));
    let folder = root.join("assets/objects").join(&hash[..2]);
    fs::create_dir_all(&folder)?;
    fs::write(folder.join(&hash), data)?;
    let index = serde_json::to_vec(&serde_json::json!({
        "objects": {
            "a": {"hash": hash, "size": data.len()},
            "b": {"hash": hash.to_uppercase(), "size": data.len()}
        }
    }))?;
    let spec = cached_input(root, "index.json", &index)?;
    let control = Control::default();

    install(root, &spec, &[], false, false, &control, |_| {
        #[cfg(not(target_os = "android"))]
        runtime_ready(&control);
        Ok(())
    })?;

    let progress = control.snapshot();
    assert_eq!((progress.files, progress.total_files), (1, 1));
    assert_eq!(progress.bytes, data.len() as u64);
    assert_eq!(progress.total_bytes, progress.bytes);
    assert_eq!(progress.fraction(), Some(1.0));

    Ok(())
}

#[test]
fn persistent_batch_verifies_mixed_lengths_and_repairs_only_corrupt_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let large = vec![0xa5; files::BUFFER_SIZE + 31];
    let (url, server) = bamboo_download::serve(vec![
        "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nverified",
    ]);
    let files = [
        cached_input(root, "first", b"hit")?,
        cached_input(root, "large", &large)?,
        cached_input(root, "tiny", b"x")?,
        FileSpec::verified_url(
            "broken".into(),
            Url::parse(&url)?,
            hex::encode(Sha1::digest(b"verified")),
            8,
        ),
    ];
    fs::write(root.join("broken"), b"tampered")?;

    let scan = || -> Result<()> {
        let control = Control {
            download_cache: Some(root.join("parts")),
            ..Control::default()
        };
        batch(root, &control, &files)?;
        let snapshot = control.snapshot();
        assert_eq!(snapshot.files, files.len());
        assert_eq!(snapshot.bytes, large.len() as u64 + 12);
        assert_eq!(fs::read(root.join("broken"))?, b"verified");
        Ok(())
    };

    scan()?;
    assert_eq!(server.join().unwrap().len(), 1);
    scan()
}

#[test]
fn processor_reads_only_verified_inputs_while_an_unrelated_library_is_pending() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let index = cached_input(root, "index", br#"{"objects":{}}"#)?;
    let client = cached_input(root, "client", b"client")?;
    let tool = cached_input(root, "tool", b"tool")?;
    let (url, repair) = bamboo_download::serve(vec![
        "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nMP1",
    ]);
    let input = FileSpec::verified_url(
        "mapping".into(),
        Url::parse(&url)?,
        hex::encode(Sha1::digest(b"MP1")),
        3,
    );

    fs::write(root.join("mapping"), b"bad")?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    let library = FileSpec::verified_url(
        "unrelated".into(),
        Url::parse(&format!("http://{}/slow", server.local_addr()?))?,
        hex::encode(Sha1::digest(b"LB2")),
        3,
    );
    let (release, wait) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || -> Result<()> {
        let (mut socket, _) = server.accept()?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;

        for line in BufReader::new(&socket).lines() {
            if line?.is_empty() {
                break;
            }
        }

        wait.recv_timeout(Duration::from_secs(3))?;
        socket.write_all(
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nLB2".as_bytes(),
        )?;

        Ok(())
    });
    let control = Control::default();

    install(
        root,
        &index,
        &[Group {
            root,
            stage: Stage::Client,
            files: &[client],
        }],
        true,
        true,
        &control,
        |dependencies| {
            #[cfg(not(target_os = "android"))]
            runtime_ready(&control);
            dependencies.discovered(&[library], &[tool, input])?;

            for path in ["client", "tool", "mapping"] {
                require(&control, Path::new(path))?;
            }

            assert_eq!(fs::read(root.join("mapping"))?, b"MP1");
            assert!(!root.join("unrelated").exists());
            control.phase_finished(Stage::Processors);
            release.send(())?;

            Ok(())
        },
    )?;
    assert_eq!(repair.join().unwrap().len(), 1);
    worker.join().unwrap()?;
    assert_eq!(fs::read(root.join("unrelated"))?, b"LB2");
    assert_eq!(control.snapshot().files, 4);

    Ok(())
}

#[test]
fn preparation_failure_wakes_sibling_and_preserves_the_cause() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let index = cached_input(root, "index", br#"{"objects":{}}"#)?;

    for java_fails in [false, true] {
        let control = Control::default();
        let error = install(root, &index, &[], true, true, &control, |_dependencies| {
            let step = |java: bool| {
                prepare_step(&control, || {
                    if java == java_fails {
                        anyhow::bail!(if java {
                            "runtime failed"
                        } else {
                            "loader failed"
                        });
                    }

                    transfer::run(async {
                        tokio::time::timeout(
                            Duration::from_secs(2),
                            control.until_interrupted(std::future::pending::<()>()),
                        )
                        .await
                        .expect("sibling did not observe cancellation")
                    })
                })
            };

            std::thread::scope(|scope| {
                let java = scope.spawn(|| step(true));
                let loader = step(false);
                loader.and(java.join().unwrap())
            })
        })
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            if java_fails {
                "runtime failed"
            } else {
                "loader failed"
            }
        );
        assert!(control.progress.lock().unwrap().inventory.is_none());
    }

    Ok(())
}

#[test]
fn failed_pack_file_is_repaired_without_repeating_verified_downloads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let pack = root.join("pack");

    fs::create_dir(&pack)?;
    let index = cached_input(root, "index", br#"{"objects":{}}"#)?;
    let client = cached_input(root, "client", b"client")?;
    let kept = cached_input(&pack, "client", b"pack data")?;
    let (url, server) = bamboo_download::serve(vec![
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nPK3",
    ]);
    let missing = FileSpec::verified_url(
        "missing".into(),
        Url::parse(&url)?,
        hex::encode(Sha1::digest(b"PK3")),
        3,
    );
    let groups = [
        Group {
            root,
            stage: Stage::Client,
            files: &[client],
        },
        Group {
            root: &pack,
            stage: Stage::PackFiles,
            files: &[kept, missing],
        },
    ];

    for retry in [false, true] {
        let control = Control::default();
        let result = install(
            root,
            &index,
            &groups,
            true,
            true,
            &control,
            |dependencies| {
                #[cfg(not(target_os = "android"))]
                runtime_ready(&control);
                dependencies.discovered(&[], &[])?;
                require(&control, Path::new("client"))?;
                control.phase_finished(Stage::Processors);

                Ok(())
            },
        );

        if retry {
            result?;
            assert_eq!(fs::read(pack.join("missing"))?, b"PK3");
            assert_eq!(control.snapshot().files, 3);
        } else {
            assert!(format!("{:#}", result.unwrap_err()).contains("404"));
            assert!(!pack.join("missing").exists());
        }

        assert_eq!(fs::read(root.join("client"))?, b"client");
        assert_eq!(fs::read(pack.join("client"))?, b"pack data");
    }

    assert_eq!(server.join().unwrap().len(), 2);

    Ok(())
}

#[test]
fn cancelling_a_processor_waiting_for_a_file_releases_the_installation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let index = cached_input(root, "index", br#"{"objects":{}}"#)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;

    listener.set_nonblocking(true)?;
    let tool = FileSpec::verified_url(
        "tool".into(),
        Url::parse(&format!("http://{}/tool", listener.local_addr()?))?,
        hex::encode(Sha1::digest(b"blocked-tool")),
        12,
    );
    let control = Control::default();

    std::thread::scope(|scope| -> Result<()> {
        let job = scope.spawn(|| {
            install(root, &index, &[], true, true, &control, |dependencies| {
                #[cfg(not(target_os = "android"))]
                runtime_ready(&control);
                dependencies.discovered(&[], &[tool])?;
                require(&control, Path::new("tool"))?;
                panic!("processor ran before its input was published");
            })
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let _connection = loop {
            match listener.accept() {
                Ok(pair) => break pair,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(2))
                }
                Err(e) => {
                    control.cancel();
                    return Err(e.into());
                }
            }
        };

        control.cancel();
        let result: Result<()> = job.join().unwrap();
        assert!(result.is_err());
        assert!(!root.join("tool").exists());
        assert!(control.progress.lock().unwrap().inventory.is_none());

        Ok(())
    })
}
