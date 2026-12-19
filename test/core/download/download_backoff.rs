use super::*;
use crate::download::{Endpoint, Paused, Policy, run};
use std::{
    cell::Cell,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
};

pub(crate) fn note(url: &Url, status: StatusCode, delay: &'static str) -> anyhow::Error {
    let mut headers = header::HeaderMap::new();
    headers.insert(header::RETRY_AFTER, header::HeaderValue::from_static(delay));
    observe(url, status, &headers).unwrap_err()
}

#[test]
fn parses_decimal_and_http_dates_including_expired_dates() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(784111775);
    for value in [
        "Sun, 06 Nov 1994 08:49:37 GMT",
        "Sunday, 06-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37 1994",
        "2",
        "002",
    ] {
        assert_eq!(
            retry_after(value, now),
            Some(Duration::from_secs(2)),
            "{value}"
        );
    }

    for value in ["0", "Sun, 06 Nov 1994 08:49:30 GMT"] {
        assert_eq!(retry_after(value, now), Some(Duration::ZERO));
    }

    for value in ["", "+1", "-1", "1.5", "4 seconds", "yesterday"] {
        assert_eq!(retry_after(value, now), None, "{value}");
    }

    assert_eq!(
        retry_after("18446744073709551616", now),
        Some(Duration::from_secs(u64::MAX))
    );
}

#[test]
fn server_deadline_is_shared_and_cannot_be_shortened() {
    let url = Url::parse("https://cooldown.test/path").unwrap();
    let error = note(&url, StatusCode::SERVICE_UNAVAILABLE, "240");
    assert!(error.downcast_ref::<Deferred>().unwrap().sent);
    note(&url, StatusCode::TOO_MANY_REQUESTS, "1");
    let same = Url::parse("https://cooldown.test:443/another-file").unwrap();
    let error = check(&same).unwrap_err();
    let deferred = error.downcast_ref::<Deferred>().unwrap();

    assert!(!deferred.sent);
    assert!(deferred.cooldown.remaining(Instant::now()) > Duration::from_secs(238));

    for other in [
        "http://cooldown.test:443/path",
        "https://cooldown.test:444/path",
        "https://other.test/path",
    ] {
        check(&Url::parse(other).unwrap()).unwrap();
    }

    let control = Control::default();
    let calls = Cell::new(0);
    let error = run(async {
        tokio::time::timeout(
            Duration::from_secs(1),
            retry(&control, [3].into_iter(), None, |_| async {
                calls.set(calls.get() + 1);
                check(&same)
            }),
        )
        .await?
    })
    .unwrap_err();

    assert!(error.is::<Deferred>());
    assert_eq!(calls.get(), 1);
}

#[test]
fn cooldown_wait_yields_to_pause_and_cancel() {
    let url = Url::parse("https://pause-backoff.test/file").unwrap();
    note(&url, StatusCode::TOO_MANY_REQUESTS, "30");

    for pause in [true, false] {
        let control = Control::default();
        let calls = Cell::new(0);
        run(async {
            let pending = retry(&control, [1].into_iter(), None, |_| async {
                calls.set(calls.get() + 1);
                check(&url)
            });

            let interrupt = async {
                tokio::time::sleep(Duration::from_millis(10)).await;

                if pause {
                    control.set_paused(true)
                } else {
                    control.cancel()
                }
            };

            let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
                tokio::join!(pending, interrupt)
            })
            .await?;
            let error = result.unwrap_err();

            assert_eq!(error.is::<Paused>(), pause);
            assert!(!error.is::<Deferred>());
            assert_eq!(calls.get(), 1);

            Ok(())
        })
        .unwrap();
    }
}

pub(crate) struct Request {
    pub(crate) at: Instant,
    range: Option<String>,
    pub(crate) post: bool,
    pub(crate) has_api_key: bool,
    pub(crate) body: Vec<u8>,
}

pub(crate) fn serve(
    responses: Vec<impl AsRef<str> + Send + 'static>,
) -> (String, thread::JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let handle = thread::spawn(move || {
        let mut arrivals = Vec::new();
        for response in responses {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "missing HTTP request");
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let at = Instant::now();
            let mut range = None;
            let mut post = false;
            let mut has_api_key = false;
            let mut length = 0;
            let mut reader = BufReader::new(&mut socket);

            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }

                let lower = line.trim().to_ascii_lowercase();
                post |= line.starts_with("POST ");
                has_api_key |= lower.starts_with("x-api-key:");

                if let Some(value) = lower.strip_prefix("content-length: ") {
                    length = value.parse().unwrap();
                }

                if let Some(value) = lower.strip_prefix("range: ") {
                    range = Some(value.to_owned());
                }
            }

            let mut body = vec![0; length];
            std::io::Read::read_exact(&mut reader, &mut body).unwrap();
            arrivals.push(Request {
                at,
                range,
                post,
                has_api_key,
                body,
            });
            socket.write_all(response.as_ref().as_bytes()).unwrap();
        }

        arrivals
    });

    (url, handle)
}

pub(crate) const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";
const BUSY: &str = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: \
    0\r\nConnection: close\r\n\r\n";
const MISSING: &str = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

#[test]
fn another_job_waits_for_origin_without_spending_its_only_attempt() {
    let (busy_url, busy_server) = serve(vec![BUSY, OK]);
    let (healthy_url, healthy_server) = serve(vec![OK]);
    let first = Control::default();
    let second = Control::default();

    run(async {
        let busy = Endpoint {
            url: &busy_url,
            policy: Policy::Verified,
            sample: Default::default(),
        };
        let healthy = Endpoint {
            url: &healthy_url,
            policy: Policy::Verified,
            sample: Default::default(),
        };
        let error = busy.get(None, None, &first).await.err().unwrap();

        assert!(error.downcast_ref::<Deferred>().unwrap().sent);
        let (restored, other) = tokio::join!(
            retry(&second, [1].into_iter(), None, |_| busy
                .get(None, None, &second)),
            retry(&first, [1].into_iter(), None, |_| healthy
                .get(None, None, &first)),
        );

        for response in [restored?, other?] {
            assert_eq!(&response.response.bytes().await?[..], b"abc");
        }

        Ok(())
    })
    .unwrap();
    let busy = busy_server.join().unwrap();
    let healthy = healthy_server.join().unwrap();
    assert!(busy[1].at - busy[0].at >= Duration::from_secs(1));
    assert!(healthy[0].at < busy[1].at);
}

fn endpoint(url: &str) -> Endpoint<'_> {
    Endpoint {
        url,
        policy: Policy::Loopback,
        sample: Default::default(),
    }
}

#[test]
fn missing_fallback_returns_to_the_cooling_first_source() {
    let (first, first_server) = serve(vec![BUSY, OK]);
    let (missing, missing_server) = serve(vec![MISSING]);
    let initial = Control::default();
    let install = Control::default();
    let sources = [endpoint(&first), endpoint(&missing)];

    run(async {
        assert!(
            sources[0]
                .get(None, None, &initial)
                .await
                .err()
                .unwrap()
                .is::<Deferred>()
        );
        let body = retry(&install, [1, 1].into_iter(), None, |i: usize| {
            sources[i].get(None, None, &install)
        })
        .await?;
        assert_eq!(&body.response.bytes().await?[..], b"abc");
        Ok(())
    })
    .unwrap();
    let first = first_server.join().unwrap();
    let missing = missing_server.join().unwrap();
    assert!(missing[0].at < first[1].at);
    assert!(first[1].at - first[0].at >= Duration::from_secs(1));
}

#[test]
fn chooses_the_first_recovering_source_when_both_are_cooling() {
    let slow_socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let slow = format!("http://{}/slow", slow_socket.local_addr().unwrap());
    let (fast, fast_server) = serve(vec![OK]);
    let sources = [endpoint(&slow), endpoint(&fast)];

    note(
        &Url::parse(&slow).unwrap(),
        StatusCode::SERVICE_UNAVAILABLE,
        "20",
    );
    note(
        &Url::parse(&fast).unwrap(),
        StatusCode::SERVICE_UNAVAILABLE,
        "1",
    );
    let control = Control::default();
    run(async {
        let body = tokio::time::timeout(
            Duration::from_secs(5),
            retry(&control, [1, 1].into_iter(), None, |i: usize| {
                sources[i].get(None, None, &control)
            }),
        )
        .await??;
        assert_eq!(&body.response.bytes().await?[..], b"abc");
        Ok(())
    })
    .unwrap();
    assert_eq!(fast_server.join().unwrap().len(), 1);
}

#[test]
fn a_redirect_throttles_only_its_actual_target_origin() {
    let (target, target_server) = serve(vec![BUSY, OK]);
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let (entry, entry_server) = serve(vec![redirect]);
    let control = Control::default();

    run(async {
        let response = endpoint(&entry)
            .get(None, None, &control)
            .await
            .err()
            .unwrap();
        assert_eq!(
            response.downcast_ref::<Deferred>().unwrap().origin,
            Url::parse(&target)?.origin()
        );
        check(&Url::parse(&entry)?)?;
        let target = endpoint(&target);
        let held = target.get(None, None, &control).await.err().unwrap();
        assert!(!held.downcast_ref::<Deferred>().unwrap().sent);
        let body = retry(&control, [1].into_iter(), None, |_| {
            target.get(None, None, &control)
        })
        .await?;
        assert_eq!(&body.response.bytes().await?[..], b"abc");

        Ok(())
    })
    .unwrap();
    assert_eq!(entry_server.join().unwrap().len(), 1);
    let target = target_server.join().unwrap();
    assert!(target[1].at - target[0].at >= Duration::from_secs(1));
}

#[test]
#[cfg(not(target_os = "android"))]
fn java_archive_retries_with_the_same_verified_prefix() {
    use crate::download::{Expected, Object};
    use sha2::{Digest, Sha256};
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("java.part");
    std::fs::write(&path, b"abcd").unwrap();
    let sum = hex::encode(Sha256::digest(b"abcdefgh"));
    let archive = Object {
        size: Some(8),
        limit: 100,
        digest: Expected::Sha256(&sum),
        split: true,
    };
    let (url, server) = serve(vec![
        "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 1\r\n\
            Content-Length: 0\r\nConnection: close\r\n\r\n",
        "HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\nContent-Range: \
            bytes 4-7/8\r\nConnection: close\r\n\r\nefgh",
    ]);
    let control = Control::default();
    let source = endpoint(&url);

    assert_eq!(
        run(retry(&control, [3].into_iter(), None, |_| archive.fetch(
            &source,
            &path,
            &control,
            &|_, _| {},
            &|| {}
        )))
        .unwrap(),
        8
    );
    assert_eq!(std::fs::read(path).unwrap(), b"abcdefgh");
    let requests = server.join().unwrap();
    assert!(
        requests
            .iter()
            .all(|r| r.range.as_deref() == Some("bytes=4-"))
    );
    assert!(requests[1].at - requests[0].at >= Duration::from_secs(1));
}

#[test]
fn successful_mirror_never_waits_for_the_official_endpoint() {
    run(async {
        let control = Control::default();
        let result = retry(&control, [1, 3].into_iter(), None, async |index| {
            assert_eq!(index, 0, "a successful download must not start a fallback");
            Ok(42)
        })
        .await?;
        assert_eq!(result, 42);
        Ok(())
    })
    .unwrap();
}

#[test]
fn catalog_bridge_follows_checked_redirects_and_bounds_the_stream() -> anyhow::Result<()> {
    use crate::download::{catalog_request, metadata};
    let (target, origin) = serve(vec![OK]);
    let (url, redirect) = serve(vec![format!(
        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )]);
    let bytes = run(catalog_request(move || {
        run(metadata(
            &url,
            Policy::Loopback,
            3,
            true,
            &Control::default(),
        ))
    }))?;

    assert_eq!(bytes, b"abc");
    assert_eq!(redirect.join().unwrap().len(), 1);
    assert_eq!(origin.join().unwrap().len(), 1);

    for response in [
        OK,
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: \
            close\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    ] {
        let (url, server) = serve(vec![response]);
        let error = run(metadata(
            &url,
            Policy::Loopback,
            2,
            false,
            &Control::default(),
        ))
        .unwrap_err();
        assert!(error.to_string().contains("超过大小限制"), "{error:#}");
        server.join().unwrap();
    }

    Ok(())
}
