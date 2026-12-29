use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tempfile::{NamedTempFile, TempDir};
use url::Url;

#[cfg(unix)]
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
#[cfg(windows)]
use std::os::windows::process::CommandExt;

use super::{
    Mode, RoomInvite, RoomState,
    invite::{HOST_BOOTSTRAP, PublicNodes, connected_nodes},
};

const RELEASE: &str = "https://github.com/burningtnt/Terracotta/releases/download/v0.4.2";
const VERSION: &str = "0.4.2";

fn package() -> Option<(&'static str, u64, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some((
            "linux-x86_64",
            10_165_199,
            "675c4fd6c74d49ed8165151ba2be5b6582e0af20fb6d912074543c2484b1e10a",
        )),
        ("linux", "aarch64") => Some((
            "linux-arm64",
            8_834_068,
            "845285ff264ac5fbc16db1a1605ad190e7fa64196516068cc309de5a1d2bf66d",
        )),
        ("windows", "x86_64") => Some((
            "windows-x86_64",
            8_135_914,
            "07ebe139e3ca5f74576e58b1a96efe59abdfbe148d3f1a49bfdca8b6f70745f0",
        )),
        ("windows", "aarch64") => Some((
            "windows-arm64",
            7_211_225,
            "acfab0a87a02dedc6dab7c05303186c8907f56f815548b693fb3324358da7d14",
        )),
        ("macos", "x86_64") => Some((
            "macos-x86_64",
            14_738_467,
            "16306157d89423ce79fa901cdb75a6386ec1a9b1bd43a5d47c2c47cf01a16b86",
        )),
        ("macos", "aarch64") => Some((
            "macos-arm64",
            12_320_189,
            "13de7f9ce8733971b23493fabbe7e16d480f1e0d16a6265b4861f5a01bbecb60",
        )),
        _ => None,
    }
}

pub fn supported() -> bool {
    package().is_some()
}

pub struct Room {
    child: Child,
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
    directory: TempDir,
    agent: reqwest::Client,
    base: Option<Url>,
    peer_cli: Option<(PathBuf, u16)>,
    public_nodes: PublicNodes,
}

#[derive(Deserialize)]
struct Handshake {
    port: u16,
}

#[derive(Deserialize)]
struct Meta {
    version: String,
}

impl Room {
    pub fn start(cache: &Path, mode: Mode, player: &str) -> Result<Self> {
        let (arch, size, digest) = package().context("当前架构没有陶瓦联机发行包")?;
        fs::create_dir_all(cache)?;
        let name = format!("terracotta-{VERSION}-{arch}");
        let archive = cache.join(format!("{name}-pkg.tar.gz"));
        let packed = cached_archive(&archive, size, digest)?;
        let directory = tempfile::Builder::new()
            .prefix("session-")
            .tempdir_in(cache)?;
        let root = directory.path().canonicalize()?;
        let executable_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let executable = root.join(&executable_name);
        let mut tar = tar::Archive::new(GzDecoder::new(packed.as_slice()));

        for member in tar.entries()? {
            let mut member = member?;
            let path = member.path()?;

            if path != Path::new(&executable_name)
                && !(cfg!(windows) && path == Path::new("VCRUNTIME140.DLL"))
            {
                continue;
            }

            ensure!(
                member.header().entry_type().is_file() && member.size() <= 64 * 1024 * 1024,
                "陶瓦归档的文件无效"
            );
            let mut file = File::create_new(root.join(path))?;
            io::copy(&mut member, &mut file)?;
            #[cfg(unix)]
            file.set_permissions(fs::Permissions::from_mode(0o700))?;
        }

        ensure!(
            executable.is_file() && (!cfg!(windows) || root.join("VCRUNTIME140.DLL").is_file()),
            "陶瓦归档缺少运行文件"
        );
        let mut command = Command::new(executable);
        #[cfg(windows)]
        command
            .arg("--hmcl2")
            .arg(root.join("port.json"))
            .creation_flags(0x08000000)
            .env("TMP", &root)
            .env("TEMP", &root);
        #[cfg(target_os = "macos")]
        // The --hmcl client delegates to a system-wide LaunchAgent. Own the
        // daemon and its lock in this session so no installer is necessary.
        command.arg("--daemon").env("HOME", &root);
        #[cfg(all(unix, not(target_os = "macos")))]
        command.arg("--hmcl").arg(root.join("port.json"));
        #[cfg(unix)]
        command.process_group(0).env("TMPDIR", &root);
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("启动陶瓦联机进程")?;
        #[cfg(windows)]
        let (child, job) = job::own(child)?;
        let agent = bamboo_download::http_client(false, true, 0, Duration::from_secs(2))?;
        let mut session = Self {
            child,
            #[cfg(windows)]
            job,
            directory,
            agent,
            base: None,
            peer_cli: None,
            public_nodes: PublicNodes::default(),
        };

        session.handshake()?;
        let base = session.base.as_ref().context("陶瓦控制接口未就绪")?;
        let route = match mode {
            Mode::Host => "state/scanning",
            Mode::Guest(_) => "state/guesting",
        };
        let mut url = base.join(route)?;

        url.query_pairs_mut().append_pair("player", player);
        {
            let mut query = url.query_pairs_mut();
            match mode {
                Mode::Host => {
                    query.append_pair("public_nodes", HOST_BOOTSTRAP);
                }
                Mode::Guest(invite) => {
                    query.append_pair("room", &invite.room);

                    for node in invite.nodes {
                        query.append_pair("public_nodes", &node);
                    }
                }
            }
        }
        bamboo_download::run(async {
            let response = session.agent.get(url.as_str()).send().await?;
            ensure!(response.status().is_success(), "HTTP {}", response.status());
            Ok(())
        })
        .context("启动陶瓦房间")?;

        Ok(session)
    }

    fn handshake(&mut self) -> Result<()> {
        let info = self.directory.path().join(if cfg!(target_os = "macos") {
            "terracotta/terracotta.lock"
        } else {
            "port.json"
        });
        let deadline = Instant::now() + Duration::from_secs(8);

        loop {
            match fs::read(&info) {
                Ok(bytes) if cfg!(target_os = "macos") && bytes.len() < 2 => {}
                Ok(bytes) => {
                    let ready = if cfg!(target_os = "macos") {
                        Handshake {
                            port: u16::from_be_bytes(
                                bytes
                                    .try_into()
                                    .map_err(|_| anyhow::anyhow!("陶瓦控制端口无效"))?,
                            ),
                        }
                    } else {
                        serde_json::from_slice(&bytes)?
                    };

                    ensure!(ready.port != 0, "陶瓦控制端口无效");
                    let base = Url::parse(&format!("http://127.0.0.1:{}/", ready.port))?;
                    let meta: Meta = self.json(&base.join("meta")?)?;
                    ensure!(meta.version == VERSION, "陶瓦控制接口版本不匹配");
                    self.base = Some(base);
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }

            ensure!(self.child.try_wait()?.is_none(), "陶瓦联机进程已退出");
            ensure!(Instant::now() < deadline, "等待陶瓦控制接口超时");
            thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn state(&mut self) -> Result<RoomState> {
        ensure!(self.child.try_wait()?.is_none(), "陶瓦联机进程已退出");
        let base = self.base.as_ref().context("陶瓦控制接口未就绪")?;
        let mut state: RoomState = self.json(&base.join("state/")?)?;

        if let RoomState::HostOk {
            room, invitation, ..
        } = &mut state
        {
            let root = self.directory.path();
            let cli = &mut self.peer_cli;
            let nodes = self.public_nodes.read(|| {
                if cli.is_none() {
                    *cli = find_peer_cli(root);
                }

                cli.as_ref()
                    .and_then(|(path, port)| read_public_peers(path, *port).ok())
                    .unwrap_or_default()
            });

            *invitation = RoomInvite::share(room, nodes);
        }

        state.validate()
    }

    fn json<T: serde::de::DeserializeOwned>(&self, url: &Url) -> Result<T> {
        let body = bamboo_download::run(async {
            let response = self.agent.get(url.as_str()).send().await?;
            ensure!(response.status().is_success(), "HTTP {}", response.status());
            bamboo_download::read_limited(response, 65536).await
        })?;

        Ok(serde_json::from_slice(&body)?)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        if let Some(base) = &self.base
            && let Ok(url) = base.join("state/ide")
        {
            let _ = bamboo_download::run(async {
                let _ = self.agent.get(url.as_str()).send().await;
                Ok(())
            });
        }

        if matches!(self.child.try_wait(), Ok(None)) {
            // The session is started in its own process group. Stop EasyTier as
            // well if the local control endpoint failed to close it.
            #[cfg(unix)]
            let _ = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
            #[cfg(windows)]
            job::terminate(&self.job);
            let _ = self.child.wait();
        }
    }
}

// Terracotta 0.4.2 exposes room state over HTTP and live connections through
// its bundled EasyTier CLI. Locate both within this room's private directory.
fn find_peer_cli(root: &Path) -> Option<(PathBuf, u16)> {
    for entry in fs::read_dir(root.join("terracotta")).ok()?.flatten() {
        let path = entry.path();
        let cli = path
            .join("embedded-easytier")
            .join(format!("easytier-cli{}", std::env::consts::EXE_SUFFIX));

        if !cli.is_file() {
            continue;
        }

        let Ok(log) = File::open(path.join("application.log")) else {
            continue;
        };

        let mut prefix = Vec::new();

        if log.take(128 * 1024).read_to_end(&mut prefix).is_err() {
            continue;
        }

        if let Some(port) = String::from_utf8_lossy(&prefix)
            .lines()
            .filter(|line| line.starts_with("[Easytier]: Starting easytier:"))
            .filter_map(|line| line.rsplit_once(", rpc=")?.1.parse::<u16>().ok())
            .next_back()
        {
            return Some((cli, port));
        }
    }

    None
}

fn read_public_peers(cli: &Path, port: u16) -> Result<Vec<String>> {
    use std::io::{Seek, SeekFrom};
    let mut output = tempfile::tempfile()?;
    let mut command = Command::new(cli);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command
        .args(["-p", &format!("127.0.0.1:{port}"), "-v", "peer"])
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(2);

    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "EasyTier peer query failed");
            break;
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("EasyTier peer query timed out");
        }

        thread::sleep(Duration::from_millis(20));
    }

    ensure!(
        output.metadata()?.len() <= 4 * 1024 * 1024,
        "EasyTier peer response too large"
    );
    output.seek(SeekFrom::Start(0))?;

    Ok(connected_nodes(&serde_json::from_reader(output)?))
}

fn cached_archive(path: &Path, length: u64, digest: &str) -> Result<Vec<u8>> {
    let verified =
        |bytes: &[u8]| bytes.len() as u64 == length && hex::encode(Sha256::digest(bytes)) == digest;

    match File::open(path) {
        Ok(file) => {
            let mut bytes = Vec::with_capacity(length as usize + 1);
            file.take(length + 1).read_to_end(&mut bytes)?;

            if verified(&bytes) {
                return Ok(bytes);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let parent = path.parent().context("陶瓦缓存目录无效")?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("陶瓦下载名称无效")?;
    let client = bamboo_download::http_client(true, false, 4, Duration::from_secs(90))?;
    let url = format!("{RELEASE}/{name}");
    let bytes = bamboo_download::run(async {
        let response = client.get(&url).send().await.context("下载陶瓦联机组件")?;
        ensure!(
            response.status().is_success(),
            "下载陶瓦联机组件（HTTP {}）",
            response.status().as_u16()
        );
        bamboo_download::read_limited(response, length as usize).await
    })?;
    ensure!(verified(&bytes), "陶瓦联机组件校验失败");
    let mut staged = NamedTempFile::new_in(parent)?;
    io::Write::write_all(&mut staged, &bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;

    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_archive_is_reused_without_fetching() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("fixture.tar.gz");
        let archive = b"cached archive";
        fs::write(&path, archive)?;
        let digest = hex::encode(Sha256::digest(archive));

        assert_eq!(
            cached_archive(&path, archive.len() as u64, &digest)?,
            archive
        );
        Ok(())
    }

    #[test]
    #[ignore = "launches the pinned Terracotta binary using its local HTTP API"]
    fn official_sidecar_transitions_to_lan_scanning() -> Result<()> {
        let directory = tempfile::tempdir()?;
        if let Some(archive) = std::env::var_os("BAMBOO_TEST_TERRACOTTA_ARCHIVE") {
            let (arch, _, _) = package().context("No upstream binary for this platform")?;
            fs::copy(
                archive,
                directory
                    .path()
                    .join(format!("terracotta-{VERSION}-{arch}-pkg.tar.gz")),
            )?;
        }

        let mut room = Room::start(directory.path(), Mode::Host, "BambooQA")?;
        let working_dir = room.directory.path().to_owned();
        let port = room.base.as_ref().unwrap().port().unwrap();

        assert_eq!(room.state()?, RoomState::HostScanning);
        drop(room);
        assert!(
            !working_dir.exists(),
            "session files still in use after leaving"
        );
        assert!(
            std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).is_err(),
            "room control endpoint still listening after leaving"
        );

        // Exercise another launch from the verified archive in the same cache.
        assert_eq!(
            Room::start(directory.path(), Mode::Host, "BambooQA")?.state()?,
            RoomState::HostScanning
        );

        Ok(())
    }
}

#[cfg(windows)]
#[path = "windows_job.rs"]
mod job;
