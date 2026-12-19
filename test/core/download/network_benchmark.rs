// Exercise the actual HTTP admission path with independent installation controls.
// Run alone: other tests in this process would share the same network slots.
use super::*;
use futures_util::{StreamExt, TryStreamExt, future::try_join_all, stream};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::Notify,
};

async fn serve(listener: TcpListener, count: usize, slow: bool, full: &Notify) -> Result<()> {
    let mut responses = tokio::task::JoinSet::new();
    for i in 1..=count {
        let (socket, _) = listener.accept().await?;
        if slow && i == 32 {
            full.notify_one();
        }

        responses.spawn(async move {
            let mut reader = BufReader::new(socket);
            let mut line = String::new();

            loop {
                line.clear();

                if reader.read_line(&mut line).await? == 0 || line == "\r\n" {
                    break;
                }
            }

            if slow {
                tokio::time::sleep(Duration::from_millis(60)).await;
            }

            reader
                .into_inner()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await
        });
    }

    while let Some(done) = responses.join_next().await {
        done??;
    }

    Ok(())
}

async fn request(url: &str, control: &Control) -> Result<()> {
    let body = metadata(url, Policy::Loopback, 2, false, control).await?;
    assert_eq!(body, b"ok");
    Ok(())
}

async fn mixed() -> Result<()> {
    let slow = TcpListener::bind("127.0.0.1:0").await?;
    let fast = TcpListener::bind("127.0.0.1:0").await?;
    let a = format!("http://{}/a", slow.local_addr()?);
    let b = format!("http://{}/b", fast.local_addr()?);
    let full = Notify::new();
    let jobs = (0..8).map(|_| Control::default()).collect::<Vec<_>>();
    let newcomer = Control::default();
    let start = Instant::now();
    let bulk = try_join_all(
        jobs.iter()
            .map(|job| try_join_all((0..8).map(|_| request(&a, job)))),
    );
    let probes = async {
        full.notified().await;
        let start = Instant::now();

        try_join_all(jobs.iter().chain([&newcomer]).map(|job| async {
            request(&b, job).await?;
            Ok::<_, anyhow::Error>(start.elapsed().as_micros())
        }))
        .await
    };
    let (_, _, _, mut times) = tokio::try_join!(
        serve(slow, 64, true, &full),
        serve(fast, 9, false, &full),
        bulk,
        probes
    )?;
    let late = times.pop().unwrap();

    times.sort_unstable();
    eprintln!(
        "mixed slowest_us={} late_us={} total_us={}",
        times[7],
        late,
        start.elapsed().as_micros()
    );

    Ok(())
}

async fn healthy() -> Result<()> {
    let fast = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/ok", fast.local_addr()?);
    let jobs = (0..4).map(|_| Control::default()).collect::<Vec<_>>();
    let start = Instant::now();
    let downloads = try_join_all(jobs.iter().map(|job| {
        stream::iter((0..64).map(|_| request(&url, job)))
            .buffer_unordered(8)
            .try_collect::<Vec<_>>()
    }));
    let full = Notify::new();

    tokio::try_join!(serve(fast, 256, false, &full), downloads)?;
    eprintln!("healthy total_us={}", start.elapsed().as_micros());

    Ok(())
}

#[test]
#[ignore = "run the loopback comparison alone with --nocapture"]
fn network_fairness_benchmark() -> Result<()> {
    crate::download::run(async {
        tokio::time::timeout(Duration::from_secs(8), async {
            mixed().await?;
            healthy().await
        })
        .await?
    })
}
