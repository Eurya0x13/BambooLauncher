use std::{
    fs::{File, OpenOptions},
    io::Write as _,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use reqwest::Response;
use serde_json::{Value, json};

use crate::minecraft::Stage;

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static OUTPUT: LazyLock<Option<Mutex<File>>> = LazyLock::new(|| {
    let path = std::env::var_os("BAMBOO_DOWNLOAD_TRACE")?;
    match OpenOptions::new().create(true).append(true).open(path) {
        Ok(file) => Some(Mutex::new(file)),
        Err(error) => {
            eprintln!("BAMBOO_DOWNLOAD_TRACE: {error}");
            None
        }
    }
});
static NEXT: AtomicU64 = AtomicU64::new(1);

pub(in crate::minecraft) fn enabled() -> bool {
    OUTPUT.is_some()
}

fn emit(kind: &str, file: Option<u64>, data: Value) {
    if let Some(output) = &*OUTPUT {
        let record = json!({
            "kind": kind, "file": file, "pid": std::process::id(),
            "t_us": START.elapsed().as_micros() as u64, "data": data,
        });
        if let Ok(mut line) = serde_json::to_vec(&record) {
            line.push(b'\n');
            let _ = output.lock().unwrap().write_all(&line);
        }
    }
}

pub(in crate::minecraft) fn now() -> Option<Instant> {
    enabled().then(Instant::now)
}

pub(in crate::minecraft) fn phase(
    kind: &str,
    file: Option<u64>,
    start: Option<Instant>,
    bytes: Option<u64>,
) {
    if let Some(start) = start {
        emit(
            kind,
            file,
            json!({"us": start.elapsed().as_micros() as u64, "bytes": bytes}),
        );
    }
}

pub(in crate::minecraft) fn begin(stage: Stage, size: Option<u64>) -> Option<u64> {
    if !enabled() {
        return None;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    emit(
        "file.start",
        Some(id),
        json!({"stage": stage, "expected_bytes": size}),
    );
    Some(id)
}

pub(in crate::minecraft) fn end(file: Option<u64>, bytes: Option<u64>) {
    if let Some(id) = file {
        emit(
            "file.end",
            Some(id),
            json!({"verified_bytes": bytes, "finished": bytes.is_some()}),
        );
    }
}

pub(in crate::minecraft) fn scan(start: Option<Instant>, hits: usize, bytes: u64, misses: usize) {
    if let Some(start) = start {
        emit(
            "cache.scan",
            None,
            json!({
                "us": start.elapsed().as_micros() as u64, "hits": hits, "bytes": bytes, "misses": misses,
            }),
        );
    }
}

pub(super) fn retry(delay: Duration, source: usize) {
    if enabled() {
        emit(
            "request.retry",
            None,
            json!({"delay_us": delay.as_micros() as u64, "source": source}),
        );
    }
}

pub(super) struct Http {
    file: Option<u64>,
    host: String,
    range: Option<(u64, Option<u64>)>,
    start: Instant,
    admitted: u64,
    headers: Option<u64>,
    protocol: Option<&'static str>,
    status: Option<u16>,
    remote: Option<std::net::SocketAddr>,
    first_data: Option<u64>,
    bytes: u64,
    eof: bool,
}

impl Http {
    pub(super) fn new(
        file: Option<u64>,
        host: &str,
        range: Option<(u64, Option<u64>)>,
    ) -> Option<Self> {
        enabled().then(|| Self {
            file,
            host: host.to_owned(),
            range,
            start: Instant::now(),
            admitted: 0,
            headers: None,
            protocol: None,
            status: None,
            remote: None,
            first_data: None,
            bytes: 0,
            eof: false,
        })
    }

    pub(super) fn admit(&mut self) {
        self.admitted = self.start.elapsed().as_micros() as u64;
    }

    pub(super) fn headers(&mut self, response: &Response) {
        self.headers = Some(self.start.elapsed().as_micros() as u64);
        self.protocol = Some(match response.version() {
            reqwest::Version::HTTP_2 => "h2",
            reqwest::Version::HTTP_11 => "http/1.1",
            reqwest::Version::HTTP_10 => "http/1.0",
            _ => "other",
        });
        self.status = Some(response.status().as_u16());
        self.remote = response.remote_addr();
    }

    pub(super) fn received(&mut self, bytes: Option<usize>) {
        if let Some(bytes) = bytes {
            self.first_data
                .get_or_insert_with(|| self.start.elapsed().as_micros() as u64);
            self.bytes += bytes as u64;
        } else {
            self.eof = true;
        }
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        emit(
            "request",
            self.file,
            json!({
                "host": self.host, "remote": self.remote, "range": self.range,
                "admit_us": self.admitted, "headers_us": self.headers, "first_data_us": self.first_data,
                "status": self.status, "protocol": self.protocol, "body_bytes": self.bytes,
                "eof": self.eof, "elapsed_us": self.start.elapsed().as_micros() as u64,
            }),
        );
    }
}

#[derive(Default)]
pub(super) struct Io {
    pub disk_wait: Duration,
    pub writing: Duration,
    pub verification: Duration,
}

impl Io {
    pub(super) fn finish(&self, file: Option<u64>) {
        if enabled() {
            emit(
                "file.io",
                file,
                json!({
                    "disk_wait_us": self.disk_wait.as_micros() as u64,
                    "write_us": self.writing.as_micros() as u64,
                    "verify_us": self.verification.as_micros() as u64,
                }),
            );
        }
    }
}

pub(super) fn elapsed(start: Option<Instant>) -> Duration {
    start.map_or(Duration::ZERO, |time| time.elapsed())
}
