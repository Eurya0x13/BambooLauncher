use super::*;
use std::cell::Cell;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::{sleep, timeout},
};

fn catalog(auto: bool) -> Choice {
    Choice {
        source: Source::Bmclapi,
        key: (Route::VersionCatalog, Metric::Metadata),
        auto,
    }
}

#[test]
fn only_automatic_critical_catalogs_can_hedge() {
    assert!(!catalog(false).hedge());

    for route in [
        Route::VersionCatalog,
        Route::ForgeCatalog,
        Route::NeoForgeCatalog,
        Route::FabricMetadata,
    ] {
        assert!(
            Choice {
                key: (route, Metric::Metadata),
                ..catalog(true)
            }
            .hedge()
        );
    }

    for route in [
        Route::MavenChecksum,
        Route::Assets,
        Route::ForgePromos,
        Route::Client,
        Route::Metadata,
    ] {
        assert!(
            !Choice {
                key: (route, Metric::Metadata),
                ..catalog(true)
            }
            .hedge()
        );
    }
}

#[test]
fn an_unmeasured_loser_is_only_retried_on_resample() {
    let now = Instant::now();
    let mut times = RouteTimings::default();
    times.record(Source::Official, now, Some(0.01));
    times.outpaced = Some(Source::Bmclapi);

    for _ in 1..RESAMPLE_EVERY {
        assert_eq!(times.preferred(now), Source::Official);
    }

    assert_eq!(times.preferred(now), Source::Bmclapi);
    times.record(Source::Bmclapi, now, Some(0.001));
    assert_eq!(times.preferred(now), Source::Bmclapi);
}

#[derive(Clone, Copy)]
struct Response {
    // Delay after the first part of a valid catalog.
    prefix: usize,
    first_ms: u64,
    delay_ms: u64,
    valid: bool,
}

fn valid(ms: u64) -> Response {
    Response {
        prefix: 0,
        first_ms: 0,
        delay_ms: ms,
        valid: true,
    }
}

const SIZE: usize = 16 * 1024;

#[derive(Default)]
struct Traffic {
    requests: Cell<usize>,
    bytes: Cell<usize>,
}

async fn serve(listener: TcpListener, response: Response, traffic: &Traffic) -> Result<()> {
    let (socket, _) = listener.accept().await?;
    let mut stream = BufReader::new(socket);

    loop {
        let mut line = String::new();
        anyhow::ensure!(stream.read_line(&mut line).await? > 0);

        if line == "\r\n" {
            break;
        }
    }

    traffic.requests.set(traffic.requests.get() + 1);
    let mut socket = stream.into_inner();
    let mut body = if response.valid {
        concat!(
            r#"{"versions":[{"id":"test","type":"release","#,
            r#""url":"https://piston-meta.mojang.com/test","#,
            r#""sha1":"0123456789abcdef0123456789abcdef01234567","#,
            r#""releaseTime":"2025-01-01T00:00:00Z"}]}"#,
        )
        .as_bytes()
        .to_vec()
    } else {
        br#"{"versions":[]}"#.to_vec()
    };

    body.resize(SIZE, b' ');
    socket
        .write_all(
            format!("HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await?;

    if response.first_ms != 0 {
        sleep(Duration::from_millis(response.first_ms)).await;
    }

    socket.write_all(&body[..response.prefix]).await?;
    traffic.bytes.set(traffic.bytes.get() + response.prefix);
    sleep(Duration::from_millis(response.delay_ms)).await;
    socket.write_all(&body[response.prefix..]).await?;
    traffic
        .bytes
        .set(traffic.bytes.get() + SIZE - response.prefix);

    Ok(())
}

#[test]
fn both_failures_preserve_the_official_status_in_either_order() -> Result<()> {
    transfer::run(async {
        let control = Control::default();
        for first in [Source::Official, Source::Bmclapi] {
            for (official, mirror) in [(404, 500), (500, 404), (400, 503)] {
                let choice = Choice {
                    source: first,
                    ..catalog(true)
                };
                let failure = choice.resolve(async |source, _| {
                    let code = match source {
                        Source::Official => official,
                        Source::Bmclapi => mirror,
                    };
                    let (url, server) = transfer::serve(vec![format!(
                        "HTTP/1.1 {code} Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )]);
                    let result = transfer::metadata(
                        &url,
                        transfer::Policy::Loopback,
                        SIZE as u64,
                        false,
                        &control,
                    )
                    .await;
                    assert_eq!(server.join().unwrap().len(), 1);
                    result
                });

                let error = timeout(Duration::from_secs(5), failure).await?.unwrap_err();
                let status = error
                    .downcast_ref::<reqwest::Error>()
                    .and_then(reqwest::Error::status);
                assert_eq!(status.map(|s| s.as_u16()), Some(official), "{error:#}");
                assert!(format!("{error:#}").contains(&mirror.to_string()));
            }
        }

        Ok(())
    })
}

async fn compare(
    auto: bool,
    first: Response,
    second: Response,
    cooldown: bool,
) -> Result<(Source, Duration, usize, usize)> {
    let a = TcpListener::bind("127.0.0.1:0").await?;
    let b = TcpListener::bind("127.0.0.1:0").await?;
    let url = |socket: &TcpListener| format!("http://{}/versions", socket.local_addr().unwrap());
    let urls = [url(&b), url(&a)];

    if cooldown {
        transfer::note(
            &Url::parse(&urls[0])?,
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            "5",
        );
    }

    let traffic = Traffic::default();
    let control = Control::default();
    let start = Instant::now();
    let task = catalog(auto).resolve(async |source, activity| {
        let bytes = transfer::tracked_metadata(
            &urls[source as usize],
            transfer::Policy::Loopback,
            SIZE as u64,
            source == Source::Bmclapi,
            &control,
            activity,
        )
        .await?;
        super::super::parse_version_catalog(&bytes)?;
        Ok(source)
    });

    // Poll both servers with the client. No delayed write or listener survives the winner.
    let servers = async {
        tokio::try_join!(serve(a, first, &traffic), serve(b, second, &traffic))?;
        std::future::pending::<Result<Source>>().await
    };
    let source = tokio::select! {
        r = task => r?,
        r = servers => r?,
        _ = sleep(Duration::from_secs(5)) => anyhow::bail!("catalog timed out"),
    };

    Ok((
        source,
        start.elapsed(),
        traffic.requests.get(),
        traffic.bytes.get(),
    ))
}

#[test]
fn stalled_primary_is_dropped_and_only_valid_catalogs_win() -> Result<()> {
    transfer::run(async {
        let stall = METADATA_STALL.as_millis() as u64;
        let slow = Response {
            prefix: 256,
            ..valid(stall + 600)
        };
        let (source, _, count, bytes) = compare(true, slow, valid(5), false).await?;
        assert_eq!((source, count, bytes), (Source::Official, 2, SIZE + 256));
        let invalid = Response {
            valid: false,
            ..valid(5)
        };
        let (source, _, count, _) = compare(true, valid(stall + 200), invalid, false).await?;
        assert_eq!((source, count), (Source::Bmclapi, 2));
        let (source, _, count, _) = compare(true, invalid, valid(5), false).await?;
        assert_eq!((source, count), (Source::Official, 2));

        Ok(())
    })
}

#[test]
fn manual_healthy_and_cooling_sources_do_not_duplicate_traffic() -> Result<()> {
    transfer::run(async {
        let past_stall = METADATA_STALL.as_millis() as u64 + 150;
        for (auto, ms, cooldown) in [
            (false, past_stall, false),
            (true, 2, false),
            (true, past_stall, true),
        ] {
            let (source, _, count, bytes) = compare(auto, valid(ms), valid(1), cooldown).await?;
            assert_eq!((source, count, bytes), (Source::Bmclapi, 1, SIZE));
        }

        Ok(())
    })
}

#[test]
fn progress_resets_the_timer_even_when_the_whole_request_is_slow() -> Result<()> {
    transfer::run(async {
        let step = METADATA_STALL.as_millis() as u64 * 2 / 3;
        let streaming = Response {
            first_ms: step,
            prefix: 512,
            ..valid(step)
        };
        let (source, _, count, bytes) = compare(true, streaming, valid(1), false).await?;
        assert_eq!((source, count, bytes), (Source::Bmclapi, 1, SIZE));
        Ok(())
    })
}

#[test]
fn cancellation_while_both_sources_are_running_stops_both() -> Result<()> {
    transfer::run(async {
        let control = Control::default();
        let a = TcpListener::bind("127.0.0.1:0").await?;
        let b = TcpListener::bind("127.0.0.1:0").await?;
        let urls = [
            format!("http://{}/", b.local_addr()?),
            format!("http://{}/", a.local_addr()?),
        ];
        let client = catalog(true).resolve(async |source, activity| {
            transfer::tracked_metadata(
                &urls[source as usize],
                transfer::Policy::Loopback,
                SIZE as u64,
                false,
                &control,
                activity,
            )
            .await
        });
        let servers = async {
            use tokio::io::AsyncReadExt;
            let ((mut first, _), (mut other, _)) = tokio::try_join!(a.accept(), b.accept())?;
            control.cancel();

            for socket in [&mut first, &mut other] {
                let mut sent = Vec::new();
                match socket.read_to_end(&mut sent).await {
                    Ok(_) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
                    Err(e) => return Err(e),
                }
            }

            Ok::<_, std::io::Error>(())
        };
        let (result, closed) = timeout(Duration::from_secs(4), async {
            tokio::join!(client, servers)
        })
        .await?;

        closed?;
        assert!(result.is_err());

        Ok(())
    })
}

#[test]
fn queued_primary_does_not_start_another_request() -> Result<()> {
    transfer::run(async {
        let pending = catalog(true).resolve(async |source, _| {
            assert_eq!(source, Source::Bmclapi);
            std::future::pending::<Result<()>>().await
        });
        assert!(timeout(METADATA_STALL * 2, pending).await.is_err());
        Ok(())
    })
}

#[test]
#[ignore = "loopback serial vs automatic catalog selection"]
fn metadata_hedge_benchmark() -> Result<()> {
    transfer::run(async {
        for i in 0..7 {
            for auto in [i % 2 == 0, i % 2 != 0] {
                for (case, response) in [
                    ("healthy", valid(20)),
                    (
                        "stall",
                        Response {
                            prefix: 256,
                            ..valid(METADATA_STALL.as_millis() as u64 + 400)
                        },
                    ),
                ] {
                    let (source, elapsed, requests, bytes) =
                        compare(auto, response, valid(20), false).await?;
                    let raced = auto && case == "stall";
                    assert_eq!(
                        source,
                        if raced {
                            Source::Official
                        } else {
                            Source::Bmclapi
                        }
                    );
                    assert_eq!(requests, if raced { 2 } else { 1 });
                    assert_eq!(bytes, SIZE + if raced { 256 } else { 0 });
                    eprintln!(
                        "catalog {case} auto={auto} us={} requests={requests} bytes={bytes}",
                        elapsed.as_micros()
                    );
                }
            }
        }

        Ok(())
    })
}
