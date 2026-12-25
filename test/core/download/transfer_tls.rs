use super::*;

#[test]
#[ignore = "requires access to the public Minecraft HTTPS endpoint"]
fn bundled_roots_work_with_http_client() -> Result<()> {
    let url = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

    super::super::run(async {
        let response = client(false, false)?.get(url).send().await?;
        ensure!(response.status().is_success());
        Ok(())
    })
}

#[test]
fn response_limits_distinguish_oversize_from_an_interrupted_body() -> Result<()> {
    let client = http_client(false, true, 0, Duration::from_secs(5))?;
    let read = |reply: &'static str| {
        let (url, server) = super::super::serve(vec![reply]);
        let result = super::super::run(async {
            let response = client.get(url).send().await?;
            read_limited(response, 3).await
        });
        assert_eq!(server.join().unwrap().len(), 1);
        result
    };

    let exact = read("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc")?;
    assert_eq!(exact, b"abc");

    for oversized in [
        "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n",
    ] {
        let error = read(oversized).unwrap_err();
        assert_eq!(error.to_string(), "响应体过大");
    }

    let error = read("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\na").unwrap_err();
    assert!(error.is::<reqwest::Error>(), "{error:#}");

    Ok(())
}
