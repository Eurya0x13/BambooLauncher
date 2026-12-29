use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
};

pub fn note(url: &Url, status: StatusCode, delay: &'static str) -> anyhow::Error {
    let mut headers = header::HeaderMap::new();
    headers.insert(header::RETRY_AFTER, header::HeaderValue::from_static(delay));
    observe(url, status, &headers).unwrap_err()
}

// Remove synthetic delays before the listener releases its port for another test.
#[cfg(test)]
pub(crate) struct LocalCooldown(Origin);

#[cfg(test)]
impl LocalCooldown {
    pub(crate) fn new(url: &Url, status: StatusCode, delay: &'static str) -> Self {
        note(url, status, delay);
        Self(url.origin())
    }
}

#[cfg(test)]
impl Drop for LocalCooldown {
    fn drop(&mut self) {
        let mut registry = COOLDOWNS.lock().unwrap();
        registry.origins.remove(&self.0);
        if registry.origins.is_empty() {
            registry.next_expiry = None;
            PENDING.store(false, Ordering::Release);
        }
    }
}

pub struct Request {
    pub at: Instant,
    pub range: Option<String>,
    pub post: bool,
    pub has_api_key: bool,
    pub body: Vec<u8>,
}

pub fn serve(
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

pub const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";
