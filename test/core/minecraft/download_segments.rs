use super::*;
use crate::minecraft::transfer::{Expected, Policy, run};
use sha1::{Digest as _, Sha1};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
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
        let data = Arc::new(
            (0..LENGTH)
                .map(|i| (i / 65537 + i % 31) as u8)
                .collect::<Vec<_>>(),
        );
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
            sync_on_complete: true,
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
                if start == PROBE + BLOCK * 2
                    && matches!(self.behavior, Behavior::Interrupt)
                    && !self.interrupted.swap(true, SeqCst)
                {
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
    let expected: Vec<_> = std::iter::once(Some((0, PROBE - 1)))
        .chain(
            (PROBE..LENGTH as u64)
                .step_by(BLOCK as usize)
                .map(|s| Some((s, (s + BLOCK).min(LENGTH as u64) - 1))),
        )
        .collect();
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    let mut ranges = fixture.records.ranges.lock().unwrap().clone();
    ranges.sort();
    assert_eq!(ranges, expected);
    assert!((2..=LANES).contains(&fixture.records.peak.load(SeqCst)));
    Ok(())
}

#[test]
fn interrupted_parallel_download_resumes_from_contiguous_prefix() -> Result<()> {
    let fixture = Fixture::new(Behavior::Interrupt);
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("archive.part");
    assert!(fixture.fetch(&path).is_err());
    assert_eq!(fs::metadata(&path)?.len(), PROBE + BLOCK * 2);
    assert_eq!(
        fs::read(&path)?,
        fixture.data[..(PROBE + BLOCK * 2) as usize]
    );
    let before = fixture.records.ranges.lock().unwrap().len();
    assert_eq!(fixture.fetch(&path)?, LENGTH as u64);
    assert_eq!(fs::read(&path)?, *fixture.data);
    let requests = fixture.records.ranges.lock().unwrap();
    assert!(
        requests[before..]
            .iter()
            .all(|r| r.is_some_and(|(s, _)| s >= PROBE + BLOCK * 2)),
        "before={before} requests={requests:?}"
    );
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
        } else {
            assert_eq!(requests.iter().filter(|r| r.is_none()).count(), 1);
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
