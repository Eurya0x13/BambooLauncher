use super::*;
use crate::minecraft::transfer::{Expected, Policy, run};
use sha1::{Digest as _, Sha1};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::Duration,
};

const LENGTH: usize = THRESHOLD as usize + 257;
type Bounds = (u64, u64);
#[derive(Clone, Copy)]
enum Behavior {
    Ranges,
    Ignore,
    Malformed,
    Interrupt,
    Stall,
    Changed,
    SlowHeaders,
}

struct Requests {
    behavior: Behavior,
    ranges: Mutex<Vec<Option<Bounds>>>,
    active: AtomicUsize,
    peak: AtomicUsize,
    stop: AtomicBool,
    interrupted: AtomicBool,
}
struct Fixture {
    url: String,
    data: Arc<Vec<u8>>,
    records: Arc<Requests>,
    server: Option<thread::JoinHandle<()>>,
}
impl Fixture {
    fn new(behavior: Behavior) -> Self {
        static DATA: OnceLock<Arc<Vec<u8>>> = OnceLock::new();
        let data = DATA
            .get_or_init(|| Arc::new((0..LENGTH).map(|i| (i / 65537 + i % 31) as u8).collect()))
            .clone();
        let records = Arc::new(Requests {
            behavior,
            ranges: Mutex::default(),
            active: 0.into(),
            peak: 0.into(),
            stop: false.into(),
            interrupted: false.into(),
        });
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        let url = format!("http://{}/archive", socket.local_addr().unwrap());
        let state = records.clone();
        let contents = data.clone();
        let server = Some(thread::spawn(move || {
            let mut workers = vec![];
            while !state.stop.load(SeqCst) {
                match socket.accept() {
                    Ok((stream, _)) => {
                        let state = state.clone();
                        let data = contents.clone();
                        workers.push(thread::spawn(move || {
                            let _ = state.serve(stream, &data);
                        }));
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1))
                    }
                    Err(e) => panic!("{e}"),
                }
            }
            for worker in workers {
                worker.join().unwrap();
            }
        }));
        Self {
            url,
            data,
            records,
            server,
        }
    }
    fn fetch(&self, path: &Path) -> Result<u64> {
        let digest = format!("{:x}", Sha1::digest(self.data.as_slice()));
        let object = Object {
            size: Some(LENGTH as u64),
            limit: LENGTH as u64,
            digest: Expected::Sha1(&digest, None),
            split: true,
        };
        let endpoint = Endpoint {
            url: &self.url,
            policy: Policy::Verified,
            sample: Default::default(),
        };
        run(object.fetch(
            &endpoint,
            path,
            &Control::default(),
            &|n, total| {
                assert!(n <= total.unwrap());
            },
            &|| {},
        ))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.records.stop.store(true, SeqCst);
        self.server.take().unwrap().join().unwrap();
    }
}

impl Requests {
    fn serve(&self, mut socket: TcpStream, data: &[u8]) -> io::Result<()> {
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        socket.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut range = None;
        let mut validator = false;
        // Dropping sibling range futures can close an accepted socket before
        // the client finishes sending its headers. That is not a full GET.
        let mut lines = BufReader::new(&socket).lines();
        let Some(request) = lines.next().transpose()? else {
            return Ok(());
        };
        if !request.starts_with("GET ") {
            return Ok(());
        }
        loop {
            let Some(line) = lines.next().transpose()? else {
                return Ok(());
            };
            let line = line.to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(s) = line.strip_prefix("range: bytes=") {
                let (a, b) = s.split_once('-').unwrap();
                range = Some((
                    a.parse::<u64>().unwrap(),
                    if b.is_empty() {
                        LENGTH as u64 - 1
                    } else {
                        b.parse::<u64>().unwrap()
                    },
                ));
            }
            validator |= line.starts_with("if-range: ");
        }
        self.ranges.lock().unwrap().push(range);
        let current = self.active.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(current, SeqCst);
        let result = (|| {
            if matches!(self.behavior, Behavior::SlowHeaders) && range.is_some_and(|(s, _)| s == 0)
            {
                thread::sleep(Duration::from_millis(300));
            }
            if let Some((start, end)) = range
                && !matches!(self.behavior, Behavior::Ignore)
                && !(matches!(self.behavior, Behavior::Changed) && validator)
            {
                let header_start = if matches!(self.behavior, Behavior::Malformed) {
                    start + 1
                } else {
                    start
                };
                write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\nETag: \"archive\"\r\nContent-Range: bytes {header_start}-{end}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len(),
                    end - start + 1
                )?;
                socket.flush()?;
                thread::sleep(Duration::from_millis(20));
                if start == PROBE
                    && matches!(self.behavior, Behavior::Interrupt | Behavior::Stall)
                    && !self.interrupted.swap(true, SeqCst)
                {
                    let delay = if matches!(self.behavior, Behavior::Stall) {
                        2400
                    } else {
                        300
                    };
                    thread::sleep(Duration::from_millis(delay));
                    return socket.write_all(&data[start as usize..start as usize + 64]);
                }
                return socket.write_all(&data[start as usize..=end as usize]);
            }
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )?;
            socket.write_all(data)
        })();
        self.active.fetch_sub(1, SeqCst);
        result
    }
}

#[test]
fn ordered_parallel_ranges_are_bounded_verified_and_not_repeated_on_cache_hit() -> Result<()> {
    let fixture = Fixture::new(Behavior::Ranges);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    assert_eq!(fs::read(&path)?, *fixture.data);
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    let mut ranges = fixture.records.ranges.lock().unwrap().clone();
    ranges.sort();
    assert_eq!(ranges[0], Some((0, PROBE - 1)));
    let mut next = 0;
    for requested in ranges {
        let (start, end) = requested.expect("segmented range");
        assert_eq!(start, next);
        assert!(end + 1 - start <= MAX_BLOCK);
        next = end + 1;
    }
    assert_eq!(next, LENGTH as u64);
    assert!((2..=LANES).contains(&fixture.records.peak.load(SeqCst)));
    Ok(())
}

#[test]
fn interrupted_parallel_download_reuses_completed_noncontiguous_ranges() -> Result<()> {
    let fixture = Fixture::new(Behavior::Interrupt);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");
    assert!(fixture.fetch(&path).is_err());
    let digest = format!("{:x}", Sha1::digest(fixture.data.as_slice()));
    let verified = run(range_state::State::load(
        &path,
        Expected::Sha1(&digest, None),
        &fixture.url,
        Some(LENGTH as u64),
        LENGTH as u64,
    ))?
    .expect("durable range journal");
    assert!(verified.received() > PROBE);
    let holes = verified.holes();
    assert_eq!(holes[0].start, PROBE);
    let before = fixture.records.ranges.lock().unwrap().len();
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    assert_eq!(fs::read(&path)?, *fixture.data);
    assert!(!range_state::sidecar(&path).exists());
    let requests = fixture.records.ranges.lock().unwrap();
    for &(start, end) in requests[before..].iter().map(|r| r.as_ref().unwrap()) {
        assert!(
            holes
                .iter()
                .any(|hole| start >= hole.start && end < hole.end),
            "resumed range overlaps saved data: {start}-{end}, {holes:?}"
        );
    }
    Ok(())
}

#[test]
fn unsupported_or_changed_ranges_fall_back_to_one_verified_stream() -> Result<()> {
    for behavior in [Behavior::Ignore, Behavior::Malformed, Behavior::Changed] {
        let fixture = Fixture::new(behavior);
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("archive.part");
        fixture.fetch(&path)?;
        assert_eq!(fs::read(&path)?, *fixture.data);
        let requests = fixture.records.ranges.lock().unwrap();
        if matches!(behavior, Behavior::Ignore) {
            assert_eq!(requests.len(), 1);
        } else if matches!(behavior, Behavior::Malformed) {
            assert_eq!(requests.iter().filter(|r| r.is_none()).count(), 1);
        } else {
            // The 200 caused by a stale If-Range already carries the complete file.
            assert!(requests.iter().all(Option::is_some));
        }
    }
    Ok(())
}

#[test]
fn corrupt_saved_prefix_requires_a_fresh_verified_stream() -> Result<()> {
    let fixture = Fixture::new(Behavior::Ranges);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");
    fs::write(&path, vec![0xff; PROBE as usize])?;
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    assert!(fs::read(&path)?.as_slice() == fixture.data.as_slice());
    let requests = fixture.records.ranges.lock().unwrap();
    assert_eq!(requests[0], Some((PROBE, 2 * PROBE - 1)));
    assert_eq!(requests.last(), Some(&None));
    Ok(())
}

#[test]
fn expensive_first_response_keeps_the_remainder_on_one_connection() -> Result<()> {
    let fixture = Fixture::new(Behavior::SlowHeaders);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    assert_eq!(
        *fixture.records.ranges.lock().unwrap(),
        vec![Some((0, PROBE - 1)), Some((PROBE, LENGTH as u64 - 1))]
    );
    Ok(())
}

#[test]
fn independent_install_can_request_the_same_host_when_first_install_is_full() -> Result<()> {
    let fixture = Fixture::new(Behavior::Ranges);
    let endpoint = Endpoint {
        url: &fixture.url,
        policy: Policy::Verified,
        sample: Default::default(),
    };
    let first = Control::default();
    let second = Control::default();
    run(async {
        let mut held = Vec::new();
        for _ in 0..8 {
            held.push(endpoint.get(Some((0, Some(0))), None, &first).await?);
        }
        let independent = tokio::time::timeout(
            Duration::from_secs(5),
            endpoint.get(Some((0, Some(0))), None, &second),
        )
        .await??;
        assert_eq!(interval(&independent), Some((0, 0, LENGTH as u64)));
        Ok(())
    })
}

#[test]
fn direct_mojang_binaries_skip_the_probe_and_official_mirrors_can_split() {
    for (url, policy, probe) in [
        (
            "https://piston-data.mojang.com/v1/objects/digest/client.jar",
            Policy::Official,
            false,
        ),
        (
            "https://bmclapi2.bangbang93.com/v1/objects/digest/client.jar",
            Policy::Mirror,
            true,
        ),
        (
            "https://libraries.minecraft.net/example.jar",
            Policy::Official,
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
fn incomplete_range_request_is_not_counted_as_a_full_get() -> Result<()> {
    let fixture = Fixture::new(Behavior::Ignore);
    let listener = TcpListener::bind("127.0.0.1:0")?;
    for partial in [
        "",
        "GE",
        "GET /archive HTTP/1.1\r\n",
        "GET /archive HTTP/1.1\r\nRange: bytes=0-3\r\n",
    ] {
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        client.write_all(partial.as_bytes())?;
        client.shutdown(std::net::Shutdown::Write)?;
        fixture.records.serve(listener.accept()?.0, &fixture.data)?;
    }
    assert!(fixture.records.ranges.lock().unwrap().is_empty());
    Ok(())
}

#[test]
fn timestamp_validator_requires_a_clear_margin_and_no_entity_tag() {
    let mut headers = header::HeaderMap::new();
    headers.insert(
        header::LAST_MODIFIED,
        header::HeaderValue::from_static("Tue, 01 Dec 2026 00:00:00 GMT"),
    );
    headers.insert(
        header::DATE,
        header::HeaderValue::from_static("Tue, 01 Dec 2026 00:00:04 GMT"),
    );
    assert!(validator(&headers).is_none());
    headers.insert(
        header::DATE,
        header::HeaderValue::from_static("Tue, 01 Dec 2026 00:02:00 GMT"),
    );
    assert_eq!(validator(&headers), headers.get(header::LAST_MODIFIED));
    headers.insert(header::ETAG, header::HeaderValue::from_static("W/\"weak\""));
    assert!(validator(&headers).is_none());
    headers.insert(header::ETAG, header::HeaderValue::from_static("\"strong\""));
    assert_eq!(validator(&headers), headers.get(header::ETAG));
}

#[test]
#[ignore = "helper process for archive restart test"]
fn archive_crash_worker() -> Result<()> {
    let url = std::env::var("BAMBOO_TEST_ARCHIVE_URL")?;
    let path = std::path::PathBuf::from(std::env::var("BAMBOO_TEST_ARCHIVE_PATH")?);
    let digest = std::env::var("BAMBOO_TEST_ARCHIVE_DIGEST")?;
    let object = Object {
        size: Some(LENGTH as u64),
        limit: LENGTH as u64,
        digest: Expected::Sha1(&digest, None),
        split: true,
    };
    let endpoint = Endpoint {
        url: &url,
        policy: Policy::Verified,
        sample: Default::default(),
    };
    run(object.fetch(&endpoint, &path, &Control::default(), &|_, _| {}, &|| {}))?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn process_exit_reuses_only_ranges_that_reached_disk() -> Result<()> {
    use std::process::{Command, Stdio};

    let fixture = Fixture::new(Behavior::Stall);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");
    let digest = format!("{:x}", Sha1::digest(fixture.data.as_slice()));
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "minecraft::transfer::segments::tests::archive_crash_worker",
            "--exact",
            "--ignored",
        ])
        .env("BAMBOO_TEST_ARCHIVE_URL", &fixture.url)
        .env("BAMBOO_TEST_ARCHIVE_PATH", &path)
        .env("BAMBOO_TEST_ARCHIVE_DIGEST", &digest)
        .stdout(Stdio::null())
        .spawn()?;
    let stop_at = Instant::now() + Duration::from_secs(4);
    let mut reached = false;
    while Instant::now() < stop_at && child.try_wait()?.is_none() {
        if run(range_state::State::load(
            &path,
            Expected::Sha1(&digest, None),
            &fixture.url,
            Some(LENGTH as u64),
            LENGTH as u64,
        ))?
        .is_some_and(|state| state.received() > PROBE && state.holes()[0].start == PROBE)
        {
            reached = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    if child.try_wait()?.is_none() {
        child.kill()?;
    }
    assert!(!child.wait()?.success());
    assert!(reached, "worker never committed a noncontiguous range");
    let saved = run(range_state::State::load(
        &path,
        Expected::Sha1(&digest, None),
        &fixture.url,
        Some(LENGTH as u64),
        LENGTH as u64,
    ))?
    .expect("checkpoint survived termination");
    let before = fixture.records.ranges.lock().unwrap().len();
    fixture.fetch(&path)?;
    assert_eq!(fs::read(&path)?, *fixture.data);
    assert!(!range_state::sidecar(&path).exists());
    let holes = saved.holes();
    for request in &fixture.records.ranges.lock().unwrap()[before..] {
        let (start, end) = request.expect("resume uses Range");
        assert!(
            holes
                .iter()
                .any(|hole| start >= hole.start && end < hole.end)
        );
    }
    Ok(())
}
