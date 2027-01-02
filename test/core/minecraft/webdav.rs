use super::*;
use std::io::{BufRead, BufReader};
use std::sync::atomic::AtomicUsize;

const REGION: &str = "game/saves/River/region/a.mca";
const COPY: &str = "game/saves/River (2)/region/a.mca";

fn sync(root: &Path, url: &str) -> Result<webdav::Summary> {
    webdav::Server::new(url, "tester".into(), "secret".into())?.sync(
        root.to_path_buf(),
        profile(),
        &Progress::default(),
    )
}

fn restore(root: &Path) -> Result<()> {
    let (list, _) = backup::perform(root, backup::Action::List)?;
    let id = list.backups[0].id.clone();
    backup::perform(root, backup::Action::Restore { id, replace: true })?;
    Ok(())
}

#[test]
fn webdav_credentials_require_a_safe_endpoint() {
    for url in [
        "http://example.org",
        "https://name:secret@example.org",
        "https://x/?a=b",
    ] {
        assert!(webdav::Server::new(url, String::new(), String::new()).is_err());
    }
}

#[test]
fn webdav_conflict_retry_and_history() -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/test", listener.local_addr()?);
    let fault = Arc::new(AtomicUsize::new(0));
    let mode = fault.clone();
    let worker = std::thread::spawn(move || -> Result<()> {
        let mut objects = BTreeMap::<String, Vec<u8>>::new();
        let mut revision = 0;
        for stream in listener.incoming() {
            let mut conn = BufReader::new(stream?);
            let mut line = String::new();
            conn.read_line(&mut line)?;
            if line.is_empty() {
                break;
            }
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                ensure!(conn.read_line(&mut headers)? > 0);
            }
            let headers = headers.to_lowercase();
            assert!(headers.contains("authorization: basic "));
            let name = line.split_whitespace().nth(1).unwrap().to_owned();
            assert!(name.starts_with("/test/bamboo-"));
            let head = name.ends_with(".json");
            let tag = format!("\"{revision}\"");
            let mut bytes = Vec::new();
            let code = if line.starts_with("PUT ") {
                let size = headers
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "));
                let mut data = vec![0; size.unwrap().parse()?];
                conn.read_exact(&mut data)?;
                let condition = if objects.contains_key(&name) {
                    format!("if-match: {tag}")
                } else {
                    "if-none-match: *".to_owned()
                };
                if head && mode.load(Relaxed) == 1 {
                    continue;
                }
                if !headers.contains(&condition) || (head && mode.load(Relaxed) == 2) {
                    412
                } else {
                    objects.insert(name, data);
                    revision += usize::from(head);
                    201
                }
            } else if let Some(data) = objects.get(&name) {
                bytes = data.clone();
                if !head && mode.load(Relaxed) == 3 {
                    bytes[0] ^= 1;
                }
                200
            } else {
                404
            };
            let stream = conn.get_mut();
            write!(
                stream,
                "HTTP/1.1 {code} Test\r\nConnection: close\r\nETag: {tag}\r\n"
            )?;
            write!(stream, "Content-Length: {}\r\n\r\n", bytes.len())?;
            stream.write_all(&bytes)?;
        }
        Ok(())
    });
    let (a, b) = (setup()?, setup()?);
    let (a, b) = (a.path(), b.path());
    world(a, b"first")?;
    assert_eq!(sync(a, &url)?.uploaded, 2);
    let client = || webdav::Server::new(&url, "tester".into(), "secret".into());
    let mut wrong = profile();
    wrong.build = Some("other".into());
    assert!(
        client()?
            .sync(b.into(), wrong, &Progress::default())
            .is_err()
    );
    assert!(!b.join(REGION).exists());
    let cancelled = Progress::default();
    cancelled.cancel();
    assert!(client()?.sync(b.into(), profile(), &cancelled).is_err());
    assert!(!b.join(REGION).exists());
    let session = backup::session_lock(&a.join("game/saves/River"))?;
    assert!(sync(a, &url).is_err());
    drop(session);
    sync(b, &url)?;
    fs::write(a.join(REGION), vec![42; (4 << 20) + 1])?;
    for mode in [1, 2] {
        fault.store(mode, Relaxed);
        assert!(sync(a, &url).is_err());
        assert_eq!(sync(b, &url)?.downloaded, 0);
    }
    fault.store(0, Relaxed);
    sync(a, &url)?;
    fault.store(3, Relaxed);
    assert!(sync(b, &url).is_err());
    assert_eq!(fs::read(b.join(REGION))?, b"first");
    fault.store(0, Relaxed);
    assert_eq!(sync(b, &url)?.downloaded, 1);
    restore(b)?;
    assert_eq!(fs::read(b.join(REGION))?, b"first");
    fs::write(a.join(REGION), b"other")?;
    sync(a, &url)?;
    assert_eq!(sync(b, &url)?.copies, ["River (2)"]);
    for root in [a, b] {
        assert!(sync(root, &url)?.copies.is_empty());
        assert_eq!(fs::read(root.join(COPY))?, b"other");
        assert_eq!(fs::read(root.join(REGION))?, b"first");
    }
    drop(TcpStream::connect(url.split('/').nth(2).unwrap())?);
    worker.join().unwrap()
}

// Run on two targets against a dedicated loopback collection, with a fresh
// TMPDIR per device. Never use the launcher's instances for this fixture.
#[test]
#[ignore = "requires two isolated clients and a fault-injecting DAV endpoint"]
fn webdav_peer() -> Result<()> {
    let dir = PathBuf::from(std::env::var("TMPDIR")?).join("bamboo-webdav-test");
    let port: u16 = std::env::var("DAV_TEST_PORT")?.parse()?;
    let url = format!("http://127.0.0.1:{port}/test");
    let region = dir.join(REGION);
    let step = std::env::var("DAV_TEST_STEP")?;
    match step.as_str() {
        "seed" => {
            world(&dir, b"seed")?;
            assert_eq!(sync(&dir, &url)?.uploaded, 2);
        }
        "pull" => {
            fs::create_dir_all(&dir)?;
            sync(&dir, &url)?;
            assert_eq!(fs::read(region)?, b"seed");
        }
        "disconnect" => {
            fs::write(&region, b"new")?;
            assert!(sync(&dir, &url).is_err());
            assert_eq!(fs::read(region)?, b"new");
        }
        "retry" => {
            sync(&dir, &url)?;
            assert_eq!(fs::read(region)?, b"new");
        }
        "restore" => {
            sync(&dir, &url)?;
            assert_eq!(fs::read(&region)?, b"new");
            restore(&dir)?;
            assert_eq!(fs::read(region)?, b"seed");
        }
        "edit" => {
            fs::write(region, b"edited")?;
            sync(&dir, &url)?;
        }
        "conflict" => assert_eq!(sync(&dir, &url)?.copies, ["River (2)"]),
        "verify" => {
            assert!(sync(&dir, &url)?.copies.is_empty());
            assert_eq!(fs::read(region)?, b"seed");
            assert_eq!(fs::read(dir.join(COPY))?, b"edited");
        }
        _ => bail!("invalid test step"),
    }
    Ok(())
}
