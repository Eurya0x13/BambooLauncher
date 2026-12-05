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
            format!("{:x}", Sha1::digest(bytes)),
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
            format!("{:x}", Sha1::digest(bytes)),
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
