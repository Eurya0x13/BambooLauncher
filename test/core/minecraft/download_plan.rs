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
            transfer::run(control.wait_downloads(&[
                Stage::Client,
                Stage::Libraries,
                Stage::PackFiles,
            ]))?;
            assert_eq!(std::fs::read(workspace.path().join("client"))?, b"client");
            assert_eq!(std::fs::read(workspace.path().join("dep"))?, b"library");
            assert_eq!(std::fs::read(pack.join("pack"))?, b"pack");
            assert!(!workspace.path().join("index").exists());
            *gate.0.lock().unwrap() = true;
            gate.1.notify_all();
            control.phase_finished(Stage::Processors);
            Ok(())
        },
    )?;
    server.join().unwrap()?;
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
    use crate::download::{OK, note, serve};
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

#[test]
fn paused_installations_leave_capacity_for_new_jobs_and_cancel_without_running() -> Result<()> {
    use crate::minecraft::{DownloadOptions, Job};
    let queued = (0..24)
        .map(|_| {
            Job::spawn(
                DownloadOptions {
                    paused: true,
                    ..Default::default()
                },
                "paused",
                |_| Ok(1),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let active = Job::spawn(DownloadOptions::default(), "active", |_| {
        transfer::run(async {
            tokio::task::yield_now().await;
            Ok(2)
        })
    })?;
    assert_eq!(active.result.recv_timeout(Duration::from_secs(3))??, 2);
    for (i, job) in queued.into_iter().enumerate() {
        if i == 0 {
            job.set_paused(false);
            assert_eq!(job.result.recv_timeout(Duration::from_secs(3))??, 1);
        } else {
            job.cancel();
            assert!(job.result.recv_timeout(Duration::from_secs(3))?.is_err());
        }
    }
    Ok(())
}
