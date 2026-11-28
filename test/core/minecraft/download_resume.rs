use std::{
    io::{BufRead as _, BufReader},
    net::TcpListener,
    thread,
    time::Duration,
};

use super::*;

fn server(
    responses: Vec<(Option<&'static str>, &'static str)>,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        for (expected, response) in responses {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        assert!(std::time::Instant::now() < deadline, "missing HTTP request");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut headers = Vec::new();
            let mut reader = BufReader::new(&mut stream);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                headers.push(line.to_ascii_lowercase());
            }
            assert_eq!(
                headers
                    .iter()
                    .find_map(|line| line.trim().strip_prefix("range: ")),
                expected,
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    (url, thread)
}

fn download(url: &str, path: &Path) -> Result<Downloaded> {
    let control = Control::default();
    let agent = crate::minecraft::files::preview_agent();
    fetch(
        path,
        Some(8),
        1024,
        |offset| Ok(range(agent.get(url), offset).call()?),
        |file, _| {
            let mut data = Vec::new();
            file.read_to_end(&mut data)?;
            Ok(data == b"abcdefgh")
        },
        |_, _| {},
        &control,
    )
}

const FULL: &str = "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nabcdefgh";
const REMAINING: &str = "HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\nContent-Range: bytes 4-7/8\r\nConnection: close\r\n\r\nefgh";

#[test]
fn interrupted_transfer_resumes_and_complete_cache_needs_no_network() {
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("artifact.part");
    let (url, server) = server(vec![
        (
            None,
            "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nabcd",
        ),
        (Some("bytes=4-"), REMAINING),
    ]);
    assert!(download(&url, &path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"abcd");
    assert_eq!(download(&url, &path).unwrap().size, 8);
    server.join().unwrap();
    assert_eq!(download(&url, &path).unwrap().size, 8);
    assert_eq!(fs::read(&path).unwrap(), b"abcdefgh");
}

#[test]
fn ignores_saved_bytes_when_server_sends_full_response() {
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("artifact.part");
    fs::write(&path, b"xxxx").unwrap();
    let (url, server) = server(vec![(Some("bytes=4-"), FULL)]);
    assert_eq!(download(&url, &path).unwrap().size, 8);
    server.join().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abcdefgh");
}

#[test]
fn checksum_mismatch_after_resume_falls_back_to_a_fresh_download() {
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("artifact.part");
    fs::write(&path, b"xxxx").unwrap();
    let (url, server) = server(vec![(Some("bytes=4-"), REMAINING), (None, FULL)]);
    assert_eq!(download(&url, &path).unwrap().size, 8);
    server.join().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abcdefgh");
}

#[test]
fn invalid_content_range_is_never_appended() {
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("artifact.part");
    fs::write(&path, b"abcd").unwrap();
    let (url, server) = server(vec![
        (
            Some("bytes=4-"),
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 5\r\nContent-Range: bytes 3-7/8\r\nConnection: close\r\n\r\ndefgh",
        ),
        (None, FULL),
    ]);
    assert_eq!(download(&url, &path).unwrap().size, 8);
    server.join().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abcdefgh");
}
