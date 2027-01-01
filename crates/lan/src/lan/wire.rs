use super::pairing::Invite;
use super::*;
use std::{
    io,
    net::{Shutdown, SocketAddr},
    sync::Mutex,
    thread,
};

const CHUNK: usize = 60 * 1024;
const TTL: Duration = Duration::from_secs(600);

pub struct Share {
    pub invitation: String,
    pub files: usize,
    pub bytes: u64,
    pub progress: Progress,
    active: Arc<Mutex<Option<TcpStream>>>,
    finished: Arc<AtomicBool>,
}

impl Share {
    pub fn completed(&self) -> bool {
        self.finished.load(Relaxed)
    }

    pub fn stopped(&self) -> bool {
        self.progress.stop.load(Relaxed)
    }
}
impl Drop for Share {
    fn drop(&mut self) {
        self.progress.cancel();

        if let Ok(lock) = self.active.lock()
            && let Some(sock) = lock.as_ref()
        {
            let _ = sock.shutdown(Shutdown::Both);
        }
    }
}

pub fn share(
    root: PathBuf,
    profile: Profile,
    scope: Scope,
    ip: Ipv4Addr,
    progress: Progress,
) -> Result<Share> {
    let mut guard = Guard::acquire(&root)?;
    let entries = inventory(&root, scope, &mut guard, &progress)?;
    let peer = receive::identity(&root, scope)?;

    drop(guard);
    let list = List {
        peer,
        profile,
        scope,
        entries,
    };
    validate(&list)?;
    ensure!(!list.entries.is_empty(), tr!("没有可传输的文件"));
    let manifest = serde_json::to_vec(&list)?;
    ensure!(manifest.len() <= MAX_LIST, tr!("传输清单过大"));
    let listener = TcpListener::bind((ip, 0))?;
    listener.set_nonblocking(true)?;
    let invite = Invite::new(ip, listener.local_addr()?.port())?;
    let active = Arc::new(Mutex::new(None));
    let finished = Arc::new(AtomicBool::new(false));
    let share = Share {
        invitation: invite.text(),
        files: list.entries.len(),
        bytes: list.entries.values().map(|b| b.size).sum(),
        progress: progress.clone(),
        active: active.clone(),
        finished: finished.clone(),
    };

    thread::Builder::new()
        .name("bamboo-lan".into())
        .spawn(move || {
            let until = Instant::now() + TTL;
            let id = snapshots::hash(&manifest);
            let files = list.entries.iter().collect::<Vec<_>>();

            while Instant::now() < until && progress.check().is_ok() {
                let (sock, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(60));
                        continue;
                    }
                    Err(_) => break,
                };

                if let Ok(mut slot) = active.lock() {
                    *slot = sock.try_clone().ok();
                }

                let result = (|| -> Result<bool> {
                    let mut conn = Connection::handshake(sock, &invite, false)?;
                    let req = conn.read()?;

                    if req == b"list" {
                        conn.send(&(manifest.len() as u32).to_be_bytes())?;

                        for chunk in manifest.chunks(CHUNK) {
                            progress.check()?;
                            conn.send(chunk)?;
                        }

                        return Ok(false);
                    }

                    ensure!(req == id.as_bytes(), "manifest");
                    let mut guard = Guard::acquire(&root)?;
                    let mut seen = BTreeSet::new();
                    conn.send(b"ok")?;
                    let mut buf = vec![0; CHUNK];
                    loop {
                        progress.check()?;
                        let batch = conn.read()?;
                        if batch == b"staging" {
                            // A slow device can spend minutes verifying and backing up the
                            // world. Do not hold game locks while waiting for the receipt.
                            drop(guard);
                            conn.sock.set_read_timeout(Some(TTL))?;
                            let receipt = conn.read()?;
                            if scope != Scope::Content {
                                let _guard = Guard::acquire(&root)?;
                                receive::acknowledge(&root, &list, receipt)?;
                            } else {
                                ensure!(receipt == b"done", "receipt");
                            }

                            conn.send(b"ok")?;
                            return Ok(true);
                        }

                        ensure!(
                            !batch.is_empty() && batch.len() % 12 == 0 && batch.len() <= 12 * 256,
                            "batch"
                        );
                        let batch = batch.to_vec();
                        for item in batch.chunks_exact(12) {
                            progress.check()?;
                            let idx = u32::from_be_bytes(item[..4].try_into()?) as usize;
                            let offset = u64::from_be_bytes(item[4..].try_into()?);
                            let &(name, blob) = files.get(idx).context("index")?;

                            ensure!(seen.insert(idx) && offset < blob.size, "offset");
                            let mut path = root.join("game");
                            directory(&path, false)?;
                            let mut parts = name.split('/').peekable();
                            while let Some(part) = parts.next() {
                                path.push(part);

                                if parts.peek().is_some() {
                                    ensure!(directory(&path, false)?, "directory");
                                }

                                if path.parent() == Some(root.join("game/saves").as_path())
                                    && !guard.sessions.contains_key(part)
                                {
                                    guard
                                        .sessions
                                        .insert(part.into(), backup::session_lock(&path)?);
                                }
                            }

                            let mut input = snapshots::file(&path)?;
                            ensure!(input.metadata()?.len() == blob.size, "source changed");
                            use std::io::Seek;
                            input.seek(io::SeekFrom::Start(offset))?;
                            let mut left = blob.size - offset;
                            while left > 0 {
                                progress.check()?;
                                let n = left.min(CHUNK as u64) as usize;
                                input.read_exact(&mut buf[..n])?;
                                conn.send(&buf[..n])?;
                                progress.bytes.fetch_add(n as u64, Relaxed);
                                left -= n as u64;
                            }
                        }
                    }
                })();

                if let Ok(mut slot) = active.lock() {
                    *slot = None;
                }

                if matches!(result, Ok(true)) {
                    finished.store(true, Relaxed);
                    break;
                }
            }

            progress.cancel();
        })?;

    Ok(share)
}

pub(super) struct Connection {
    sock: TcpStream,
    state: snow::TransportState,
    message: Vec<u8>,
    plain: Vec<u8>,
}

fn packet(sock: &mut TcpStream, buf: &mut [u8]) -> Result<usize> {
    let mut size = [0; 2];
    sock.read_exact(&mut size)?;
    let n = u16::from_be_bytes(size) as usize;
    ensure!(n > 0 && n <= buf.len(), "frame");
    sock.read_exact(&mut buf[..n])?;

    Ok(n)
}

fn send_packet(sock: &mut TcpStream, buf: &[u8]) -> Result<()> {
    sock.write_all(&(buf.len() as u16).to_be_bytes())?;
    sock.write_all(buf)?;
    Ok(())
}

#[derive(Debug)]
pub(super) struct Interrupted;

impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr!(
            "局域网传输已中断。请重新配对，未完成的文件可断点续传。"
        ))
    }
}

// Restrict retry advice to an established transfer. File reads, handshake
// failures and invalid frames must keep their own diagnostics.
fn transfer_error(error: anyhow::Error) -> anyhow::Error {
    if error.is::<io::Error>() {
        anyhow::Error::msg(Interrupted)
    } else {
        error
    }
}

impl Connection {
    // Authentication and encryption use the Noise NNpsk0 handshake. Never send
    // the invitation itself over the connection or include it in errors.
    fn handshake(mut sock: TcpStream, invite: &Invite, client: bool) -> Result<Self> {
        sock.set_nonblocking(false)?;
        sock.set_nodelay(true)?;
        sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        sock.set_write_timeout(Some(Duration::from_secs(15)))?;
        let builder = snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_SHA256".parse()?)
            .psk(0, &invite.key)?;

        let mut hs = if client {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };

        let mut message = vec![0; u16::MAX as usize];
        let mut plain = vec![0; u16::MAX as usize];

        for writing in [client, !client] {
            if writing {
                let n = hs.write_message(b"bamboo-lan/1", &mut message)?;
                send_packet(&mut sock, &message[..n])?;
            } else {
                let n = packet(&mut sock, &mut message)?;
                let len = hs.read_message(&message[..n], &mut plain)?;
                ensure!(&plain[..len] == b"bamboo-lan/1", "protocol");
            }
        }

        sock.set_read_timeout(Some(Duration::from_secs(20)))?;

        Ok(Self {
            sock,
            state: hs.into_transport_mode()?,
            message,
            plain,
        })
    }

    pub fn open(invite: &Invite) -> Result<Self> {
        let sock = TcpStream::connect_timeout(&SocketAddr::V4(invite.addr), Duration::from_secs(6))
            .context(tr!("无法连接发送端，请检查配对码、网络和防火墙。"))?;
        Self::handshake(sock, invite, true).context(tr!("配对失败，请重新生成配对码。"))
    }

    pub fn list(mut self) -> Result<(List, String)> {
        self.send(b"list")?;
        let len = u32::from_be_bytes(self.read()?.try_into()?) as usize;
        ensure!(len <= MAX_LIST, tr!("传输清单过大"));
        let mut data = Vec::with_capacity(len);
        while data.len() < len {
            let chunk = self.read()?;
            ensure!(
                !chunk.is_empty() && data.len() + chunk.len() <= len,
                tr!("传输清单无效")
            );
            data.extend_from_slice(chunk);
        }

        let list = serde_json::from_slice(&data)?;
        validate(&list)?;

        Ok((list, snapshots::hash(&data)))
    }

    pub fn send(&mut self, data: &[u8]) -> Result<()> {
        let len = self.state.write_message(data, &mut self.message)?;
        send_packet(&mut self.sock, &self.message[..len]).map_err(transfer_error)
    }

    pub fn read(&mut self) -> Result<&[u8]> {
        let n = packet(&mut self.sock, &mut self.message).map_err(transfer_error)?;
        let len = self
            .state
            .read_message(&self.message[..n], &mut self.plain)?;
        Ok(&self.plain[..len])
    }
}
