// Only the isolated test child uses a generated trust root and HTTPS_PROXY.
// No changes to the parent's environment or production certificate store.
use super::*;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::Command,
    sync::OnceLock,
    thread,
};

static ROOT: OnceLock<CertificateDer<'static>> = OnceLock::new();
const CHILD: &str = "BAMBOO_TEST_PROXY_CERT";

pub(super) fn test_roots(mut roots: rustls::RootCertStore) -> Result<rustls::RootCertStore> {
    if let Some(cert) = ROOT.get() {
        roots.add(cert.clone())?;
    }

    Ok(roots)
}

fn headers(reader: &mut impl BufRead) -> Result<String> {
    let mut request = String::new();
    loop {
        let begin = request.len();
        ensure!(reader.read_line(&mut request)? != 0, "unexpected EOF");
        ensure!(request.len() < 8192);

        if &request[begin..] == "\r\n" {
            return Ok(request);
        }
    }
}

fn proxy(rounds: usize, name: &str) -> Result<()> {
    if let Ok(cert) = std::env::var(CHILD) {
        ROOT.set(hex::decode(cert)?.into()).unwrap();
        return crate::download::run(async {
            let control = Control::default();
            for fast in [false, true] {
                for _ in 0..rounds {
                    for warm in [false, true] {
                        // The first public GET and the API POST must share a tunnel.
                        if rounds == 1 && !fast && warm {
                            let reply = query(
                                "https://catalog.test/lookup",
                                Policy::Verified,
                                Some(b"{}"),
                                64,
                                &control,
                            )
                            .await?;
                            assert_eq!(reply.success()?, br#"{"version":"ok"}"#);
                            continue;
                        }

                        let start = Instant::now();
                        let body = metadata(
                            "https://catalog.test/index",
                            Policy::Verified,
                            64,
                            fast,
                            &control,
                        )
                        .await?;
                        let value: serde_json::Value = serde_json::from_slice(&body)?;

                        assert_eq!(value["version"], "ok");
                        eprintln!(
                            "proxy fast={fast} warm={warm} us={}",
                            start.elapsed().as_micros()
                        );
                    }
                }
            }

            Ok(())
        });
    }

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = format!("http://{}", listener.local_addr()?);
    let cert = rcgen::generate_simple_self_signed(vec!["catalog.test".to_string()])?;
    let der = cert.serialize_der()?;
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![der.clone().into()],
            PrivatePkcs8KeyDer::from(cert.serialize_private_key_der()).into(),
        )?,
    );
    let server = thread::spawn(move || -> Result<()> {
        listener.set_nonblocking(true)?;

        for tunnel in 0..rounds * 2 {
            let deadline = Instant::now() + Duration::from_secs(6);
            let (socket, _) = loop {
                match listener.accept() {
                    Ok(pair) => break pair,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_micros(100))
                    }
                    Err(e) => return Err(e.into()),
                }
            };
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            socket.set_nodelay(true)?;
            let mut reader = BufReader::new(socket);
            let connect = headers(&mut reader)?;
            assert!(connect.starts_with("CONNECT catalog.test:443 HTTP/1.1\r\n"));
            let mut socket = reader.into_inner();
            socket.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
            let tls = rustls::ServerConnection::new(config.clone())?;
            let mut reader = BufReader::new(rustls::StreamOwned::new(tls, socket));

            for connection in ["keep-alive", "close"] {
                let req = headers(&mut reader)?;
                if rounds == 1 && tunnel == 0 && connection == "close" {
                    assert!(req.starts_with("POST /lookup HTTP/1.1\r\n"));
                    let mut payload = [0; 2];
                    reader.read_exact(&mut payload)?;
                    assert_eq!(&payload, b"{}");
                } else {
                    assert!(req.starts_with("GET /index HTTP/1.1\r\n"));
                }

                let body = r#"{"version":"ok"}"#;
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: \
                        {connection}\r\n\r\n{body}",
                    body.len()
                )?;
                reader.get_mut().flush()?;
            }
        }

        Ok(())
    });
    let mut command = Command::new(std::env::current_exe()?);

    for key in [
        "NO_PROXY",
        "no_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        command.env_remove(key);
    }

    let child = command
        .env("HTTPS_PROXY", &addr)
        .env("https_proxy", &addr)
        .env(CHILD, hex::encode(der))
        .args(["--exact", name, "--include-ignored", "--nocapture"])
        .output()?;
    eprint!("{}", String::from_utf8_lossy(&child.stderr));
    ensure!(child.status.success(), "proxy child failed");

    server.join().unwrap()
}

#[test]
fn metadata_reuses_connect_tunnel() -> Result<()> {
    proxy(
        1,
        "download::http::proxy_tests::metadata_reuses_connect_tunnel",
    )
}

#[test]
#[ignore = "run alone to measure CONNECT and warm requests"]
fn metadata_proxy_benchmark() -> Result<()> {
    proxy(12, "download::http::proxy_tests::metadata_proxy_benchmark")
}

#[test]
fn query_limits_chunked_and_declared_bodies() -> Result<()> {
    for response in [
        "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n1234",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: \
            close\r\n\r\n2\r\n12\r\n2\r\n34\r\n0\r\n\r\n",
    ] {
        let (url, server) = crate::download::serve(vec![response]);
        let result = crate::download::run(query(
            &url,
            Policy::Loopback,
            Some(b"{}"),
            3,
            &Control::default(),
        ));
        assert!(result.is_err_and(|e| e.to_string().contains("大小限制")));
        assert_eq!(server.join().unwrap().len(), 1);
    }

    Ok(())
}
