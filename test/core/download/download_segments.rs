use super::*;
use crate::download::{Expected, Policy, run};
use sha1::{Digest as _, Sha1};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::Duration,
};

const LENGTH: usize = THRESHOLD as usize * 12 + 257;
type Bounds = (u64, u64);
#[derive(Clone, Copy)]
enum Behavior {
    Ranges,
    Redirect,
    BmclapiClient,
    ExpiredRedirect,
    Ignore,
    Malformed,
    Interrupt,
    Stall,
    Changed,
    SlowHeaders,
    Capped,
    OtherTag,
    WeakTag,
    MissingTag,
    WrongTotal,
    Corrupt,
    SlowPeer,
}

struct Requests {
    behavior: Behavior,
    redirects: AtomicUsize,
    ranges: Mutex<Vec<Option<Bounds>>>,
    active: AtomicUsize,
    bandwidth: Mutex<()>,
    conditions: Mutex<Vec<bool>>,
    request_seen: Condvar,
    wait_for_peer: OnceLock<Arc<Requests>>,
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
            redirects: 0.into(),
            ranges: Mutex::default(),
            active: 0.into(),
            bandwidth: Mutex::default(),
            conditions: Mutex::default(),
            request_seen: Condvar::new(),
            wait_for_peer: OnceLock::new(),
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

    // Keep real holes available until the peer gets a chance to send If-Range.
    fn primary_waiting_for_peer(peer: &Self) -> Self {
        let primary = Self::new(Behavior::Ranges);
        primary
            .records
            .wait_for_peer
            .get_or_init(|| peer.records.clone());
        primary
    }

    fn fetch(&self, path: &Path) -> Result<u64> {
        let digest = hex::encode(Sha1::digest(self.data.as_slice()));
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
        if let Some(peer) = self.records.wait_for_peer.get() {
            let _guard = peer
                .conditions
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            self.records.stop.store(true, SeqCst);
            peer.request_seen.notify_all();
        } else {
            self.records.stop.store(true, SeqCst);
        }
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

        if matches!(
            self.behavior,
            Behavior::Redirect | Behavior::BmclapiClient | Behavior::ExpiredRedirect
        ) && request.starts_with("GET /archive ")
        {
            let id = self.redirects.fetch_add(1, SeqCst);
            return write!(
                socket,
                "HTTP/1.1 302 Found\r\nLocation: /node/{id}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            );
        }

        if matches!(self.behavior, Behavior::ExpiredRedirect)
            && request.starts_with("GET /node/0 ")
            && validator
        {
            return socket.write_all(
                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }

        self.ranges.lock().unwrap().push(range);
        self.conditions.lock().unwrap().push(validator);
        self.request_seen.notify_all();
        let current = self.active.fetch_add(1, SeqCst) + 1;
        self.peak.fetch_max(current, SeqCst);
        let result = (|| {
            if range.is_some_and(|(start, _)| start > 0)
                && let Some(peer) = self.wait_for_peer.get()
            {
                let (_guard, timeout) = peer
                    .request_seen
                    .wait_timeout_while(
                        peer.conditions.lock().unwrap(),
                        Duration::from_secs(10),
                        |seen| seen.len() < 2 && !self.stop.load(SeqCst),
                    )
                    .unwrap();
                if timeout.timed_out() || self.stop.load(SeqCst) {
                    return Ok(());
                }
            }

            if matches!(self.behavior, Behavior::SlowHeaders) && range.is_some_and(|(s, _)| s == 0)
            {
                thread::sleep(Duration::from_millis(2500));
            }

            if matches!(self.behavior, Behavior::BmclapiClient)
                && range.is_some_and(|(s, _)| s == 0)
            {
                thread::sleep(Duration::from_millis(350));
            }

            if let Some((start, end)) = range
                && !matches!(self.behavior, Behavior::Ignore)
                && !(matches!(self.behavior, Behavior::Changed) && validator)
            {
                if start >= data.len() as u64 {
                    return write!(
                        socket,
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\n\
                         Content-Length: 0\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                }

                let header_start = if matches!(self.behavior, Behavior::Malformed) {
                    start + 1
                } else {
                    start
                };

                let tag = match self.behavior {
                    Behavior::OtherTag => "ETag: \"different\"\r\n",
                    Behavior::WeakTag => "ETag: W/\"archive\"\r\n",
                    Behavior::BmclapiClient => {
                        "ETag: W/\"28a7979-1a2852ad8b0\"\r\n\
                         Last-Modified: Thu, 17 Dec 2026 18:01:47 GMT\r\n\
                         Date: Sat, 26 Dec 2026 18:15:20 GMT\r\n"
                    }
                    Behavior::MissingTag => "",
                    _ => "ETag: \"archive\"\r\n",
                };
                let total = data.len() + usize::from(matches!(self.behavior, Behavior::WrongTotal));

                write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\n{tag}Content-Range: bytes \
                        {header_start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: \
                        close\r\n\r\n",
                    end - start + 1
                )?;
                socket.flush()?;

                // One aggregate 96 MiB/s budget per origin, independent of lane count.
                let _budget = if matches!(self.behavior, Behavior::Capped) {
                    let guard = self.bandwidth.lock().unwrap();
                    thread::sleep(Duration::from_secs_f64(
                        (end - start + 1) as f64 / (96 * MIB) as f64,
                    ));
                    Some(guard)
                } else if matches!(self.behavior, Behavior::BmclapiClient) {
                    thread::sleep(Duration::from_millis(80));
                    None
                } else {
                    thread::sleep(Duration::from_millis(20));
                    None
                };

                if matches!(self.behavior, Behavior::SlowPeer) {
                    thread::sleep(Duration::from_secs(2));
                    return Ok(());
                }

                if matches!(self.behavior, Behavior::Corrupt) {
                    socket.write_all(&[!data[start as usize]])?;
                    return socket.write_all(&data[start as usize + 1..=end as usize]);
                }

                if start == PROBE
                    && matches!(self.behavior, Behavior::Interrupt | Behavior::Stall)
                    && !self.interrupted.swap(true, SeqCst)
                {
                    if matches!(self.behavior, Behavior::Stall) {
                        // Hold the first hole until the parent observes a durable
                        // checkpoint and kills the worker, even on a busy disk.
                        socket.set_read_timeout(Some(Duration::from_secs(20)))?;
                        let _ = io::Read::read(&mut socket, &mut [0]);
                        return Ok(());
                    }

                    thread::sleep(Duration::from_millis(300));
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
fn bmclapi_weak_etag_redirect_uses_parallel_ranges_on_client_sized_jar() -> Result<()> {
    let fixture = Fixture::new(Behavior::BmclapiClient);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("client.jar.part");
    let (_, bytes, _) = fixture.with_peer(&path, None)?;

    assert_eq!(bytes, LENGTH as u64);
    assert_eq!(fs::read(&path)?, *fixture.data);
    assert_eq!(fixture.records.redirects.load(SeqCst), 1);
    assert!((2..=LANES).contains(&fixture.records.peak.load(SeqCst)));

    Ok(())
}

#[test]
fn redirected_ranges_reuse_the_node_until_it_expires() -> Result<()> {
    for behavior in [Behavior::Redirect, Behavior::ExpiredRedirect] {
        let fixture = Fixture::new(behavior);
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("archive.part");
        let (_, bytes, _) = fixture.with_peer(&path, None)?;
        let redirects = fixture.records.redirects.load(SeqCst);

        assert_eq!(bytes, LENGTH as u64);
        assert_eq!(redirects == 1, matches!(behavior, Behavior::Redirect));
        let ranges = fixture.records.ranges.lock().unwrap();
        assert_eq!(ranges[0], Some((0, PROBE - 1)));
        assert!(ranges.len() > 2);
        assert!(ranges.iter().all(Option::is_some));
    }

    Ok(())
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
    let digest = hex::encode(Sha1::digest(fixture.data.as_slice()));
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
fn short_resume_requests_the_tail_once_and_still_checks_the_prefix() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("archive.part");
    let fixture = Fixture::new(Behavior::Ranges);

    for gap in [1, PROBE, PROBE + 1] {
        let start = LENGTH as u64 - gap;
        fs::write(&path, &fixture.data[..start as usize])?;
        assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
        assert_eq!(fs::read(&path)?, *fixture.data);
        let requests = std::mem::take(&mut *fixture.records.ranges.lock().unwrap());
        assert_eq!(requests, [Some((start, LENGTH as u64 - 1))]);
    }

    let start = LENGTH as u64 - 1;
    fs::write(&path, &fixture.data[..start as usize])?;
    fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .write_all(&[0xff])?;
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    assert_eq!(fs::read(&path)?, *fixture.data);
    assert_eq!(
        *fixture.records.ranges.lock().unwrap(),
        [Some((start, LENGTH as u64 - 1)), None]
    );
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
        for _ in 0..crate::download::http::HOST_LIMIT {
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
fn timestamp_validator_requires_a_clear_margin_and_recovers_from_weak_or_azure_etags() {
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
    // BMCLAPI sends weak ETags (W/"...") alongside Last-Modified.
    headers.insert(header::ETAG, header::HeaderValue::from_static("W/\"weak\""));
    assert_eq!(validator(&headers), headers.get(header::LAST_MODIFIED));
    // Mojang's Azure CDN sends unquoted hex ETags alongside Last-Modified.
    headers.insert(
        header::ETAG,
        header::HeaderValue::from_static("0x8DF5C4BEE2F0286"),
    );
    assert_eq!(validator(&headers), headers.get(header::LAST_MODIFIED));
    // A valid strong ETag takes priority over Last-Modified.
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
    let digest = hex::encode(Sha1::digest(fixture.data.as_slice()));
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "download::segments::tests::archive_crash_worker",
            "--exact",
            "--ignored",
        ])
        .env("BAMBOO_TEST_ARCHIVE_URL", &fixture.url)
        .env("BAMBOO_TEST_ARCHIVE_PATH", &path)
        .env("BAMBOO_TEST_ARCHIVE_DIGEST", &digest)
        .stdout(Stdio::null())
        .spawn()?;
    let stop_at = Instant::now() + Duration::from_secs(15);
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

impl Fixture {
    fn with_peer(&self, path: &Path, peer: Option<&Fixture>) -> Result<(Duration, u64, u64)> {
        let digest = hex::encode(Sha1::digest(self.data.as_slice()));
        let object = Object {
            size: Some(LENGTH as u64),
            limit: LENGTH as u64,
            digest: Expected::Sha1(&digest, None),
            split: true,
        };

        fn endpoint(fixture: &Fixture) -> Endpoint<'_> {
            Endpoint {
                url: &fixture.url,
                policy: Policy::Loopback,
                sample: Default::default(),
            }
        }

        let primary = endpoint(self);
        let other = peer.map(endpoint);
        let start = Instant::now();
        let verified = run(object.fetch_verified(
            &primary,
            other.as_ref(),
            path,
            &Control::default(),
            &|n, total| {
                assert!(n <= total.unwrap());
            },
            &|| {},
        ))?;
        let elapsed = start.elapsed();

        assert_eq!(verified.bytes, LENGTH as u64);
        assert_eq!(fs::read(path)?.as_slice(), self.data.as_slice());
        assert!(!range_state::sidecar(path).exists());

        Ok((
            elapsed,
            primary.sample.bytes.get(),
            other.map_or(0, |e| e.sample.bytes.get()),
        ))
    }
}

#[test]
fn peer_uses_a_real_hole_then_pins_the_tag_and_keeps_the_lane_limit() -> Result<()> {
    let peer = Fixture::new(Behavior::Ranges);
    let primary = Fixture::primary_waiting_for_peer(&peer);
    let temp = tempfile::tempdir()?;
    let (_, first, second) = primary.with_peer(&temp.path().join("archive.part"), Some(&peer))?;

    assert_eq!(first + second, LENGTH as u64);
    assert!(second > PROBE);
    assert_eq!(peer.records.peak.load(SeqCst), 1);
    assert!(primary.records.peak.load(SeqCst) <= LANES);
    let conditions = peer.records.conditions.lock().unwrap();
    assert!(!conditions[0] && conditions[1..].iter().all(|sent| *sent));
    let mut spans = primary.records.ranges.lock().unwrap().clone();
    spans.extend(peer.records.ranges.lock().unwrap().iter().copied());
    spans.sort();
    let mut next = 0;
    for span in spans {
        let (start, end) = span.expect("unexpected full GET");
        assert_eq!(start, next);
        next = end + 1;
    }

    assert_eq!(next, LENGTH as u64);

    Ok(())
}

#[test]
fn peer_requires_matching_strong_etag_total_and_bounds() -> Result<()> {
    for behavior in [
        Behavior::OtherTag,
        Behavior::WeakTag,
        Behavior::MissingTag,
        Behavior::WrongTotal,
        Behavior::Malformed,
    ] {
        let peer = Fixture::new(behavior);
        let endpoint = Endpoint {
            url: &peer.url,
            policy: Policy::Loopback,
            sample: Default::default(),
        };
        let tag = header::HeaderValue::from_static("\"archive\"");
        let (outcome, ..) = run(range(
            &endpoint,
            PROBE..PROBE * 2,
            Some(LENGTH as u64),
            Condition::Peer {
                expected: &tag,
                confirmed: false,
            },
            &Control::default(),
        ))?;

        assert!(matches!(outcome, RangeBody::Changed));
        assert_eq!(endpoint.sample.bytes.get(), 0);
    }

    Ok(())
}

#[test]
fn peer_ignoring_if_range_returns_its_hole_to_the_primary() -> Result<()> {
    let peer = Fixture::new(Behavior::Changed);
    let primary = Fixture::primary_waiting_for_peer(&peer);
    let temp = tempfile::tempdir()?;
    let (_, first, second) = primary.with_peer(&temp.path().join("archive.part"), Some(&peer))?;

    assert_eq!(first + second, LENGTH as u64);
    assert_eq!(second, PROBE);
    assert_eq!(*peer.records.conditions.lock().unwrap(), [false, true]);
    assert!(
        primary
            .records
            .ranges
            .lock()
            .unwrap()
            .iter()
            .all(Option::is_some)
    );

    Ok(())
}

#[test]
fn matching_etags_never_override_the_manifest_digest() -> Result<()> {
    let primary = Fixture::new(Behavior::Ranges);
    let peer = Fixture::new(Behavior::Corrupt);
    let temp = tempfile::tempdir()?;
    let (_, first, second) = primary.with_peer(&temp.path().join("archive.part"), Some(&peer))?;

    assert!(second > 0);
    assert_eq!(first + second, 2 * LENGTH as u64);
    assert_eq!(primary.records.ranges.lock().unwrap().last(), Some(&None));

    Ok(())
}

#[test]
fn peer_stall_is_recovered_without_a_full_redownload() -> Result<()> {
    let primary = Fixture::new(Behavior::Ranges);
    let peer = Fixture::new(Behavior::SlowPeer);
    let temp = tempfile::tempdir()?;
    let (_, first, second) = primary.with_peer(&temp.path().join("archive.part"), Some(&peer))?;

    assert_eq!((first, second), (LENGTH as u64, 0));
    assert_eq!(peer.records.ranges.lock().unwrap().len(), 1);
    assert!(
        primary
            .records
            .ranges
            .lock()
            .unwrap()
            .iter()
            .all(Option::is_some)
    );

    Ok(())
}

#[test]
#[ignore = "paired loopback transfers, run in release mode without other workloads"]
fn cross_origin_benchmark() -> Result<()> {
    for (case, mode) in [("capped", Behavior::Capped), ("uncapped", Behavior::Ranges)] {
        for i in 0..5 {
            for multi in [i % 2 == 0, i % 2 != 0] {
                let primary = Fixture::new(mode);
                let peer = multi.then(|| Fixture::new(mode));
                let temp = tempfile::tempdir()?;
                let (elapsed, first, second) =
                    primary.with_peer(&temp.path().join("archive.part"), peer.as_ref())?;

                assert_eq!(first + second, LENGTH as u64);
                assert_eq!(second > 0, multi);
                let requests = primary.records.ranges.lock().unwrap().len()
                    + peer
                        .as_ref()
                        .map_or(0, |f| f.records.ranges.lock().unwrap().len());
                eprintln!(
                    "origins {case} multi={multi} us={} primary={first} peer={second} \
                        requests={requests}",
                    elapsed.as_micros()
                );
            }
        }
    }

    Ok(())
}

#[test]
fn restart_reuses_mixed_ranges_without_needing_the_peer() -> Result<()> {
    let primary = Fixture::new(Behavior::Interrupt);
    let peer = Fixture::new(Behavior::Ranges);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");

    assert!(primary.with_peer(&path, Some(&peer)).is_err());
    let saved = peer.records.ranges.lock().unwrap()[0].unwrap();
    let before = primary.records.ranges.lock().unwrap().len();
    primary.fetch(&path)?;
    assert_eq!(fs::read(path)?.as_slice(), primary.data.as_slice());

    for span in &primary.records.ranges.lock().unwrap()[before..] {
        let (left, right) = span.expect("unexpected restart");
        assert!(right < saved.0 || left > saved.1);
    }

    Ok(())
}

#[test]
fn peer_cooldown_is_respected_without_delaying_the_primary() -> Result<()> {
    let primary = Fixture::new(Behavior::Ranges);
    let peer = Fixture::new(Behavior::Ranges);
    let temp = tempfile::tempdir()?;

    let _cooldown = crate::download::backoff::support::LocalCooldown::new(
        &url::Url::parse(&peer.url)?,
        StatusCode::TOO_MANY_REQUESTS,
        "60",
    );
    let (_, first, second) = primary.with_peer(&temp.path().join("archive.part"), Some(&peer))?;
    assert_eq!((first, second), (LENGTH as u64, 0));
    assert!(peer.records.ranges.lock().unwrap().is_empty());

    Ok(())
}
