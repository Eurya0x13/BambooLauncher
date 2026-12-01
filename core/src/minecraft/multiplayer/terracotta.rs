use std::{
    fs::{self, File},
    io::{self, Read},
    net::IpAddr,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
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

use super::ServerAddress;

const RELEASE: &str = "https://github.com/burningtnt/Terracotta/releases/download/v0.4.2";
const VERSION: &str = "0.4.2";

fn package() -> Option<(&'static str, u64, &'static str)> {
    match std::env::consts::ARCH {
        "x86_64" => Some((
            "x86_64",
            10_165_199,
            "675c4fd6c74d49ed8165151ba2be5b6582e0af20fb6d912074543c2484b1e10a",
        )),
        "aarch64" => Some((
            "arm64",
            8_834_068,
            "845285ff264ac5fbc16db1a1605ad190e7fa64196516068cc309de5a1d2bf66d",
        )),
        _ => None,
    }
}

pub fn supported() -> bool {
    package().is_some()
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum RoomState {
    Waiting,
    HostScanning,
    HostStarting {
        room: String,
    },
    HostOk {
        room: String,
        profiles: Vec<Member>,
    },
    GuestConnecting,
    GuestStarting,
    GuestOk {
        url: ServerAddress,
        profiles: Vec<Member>,
    },
    Exception {
        #[serde(rename = "type")]
        kind: u8,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Member {
    pub name: String,
}

pub enum Mode {
    Host,
    Guest(String),
}

impl Mode {
    pub fn join(code: &str) -> Result<Self> {
        let code = code.trim().to_ascii_uppercase();
        let groups = code.strip_prefix("U/").context("请输入有效的陶瓦房间码")?;
        let groups: Vec<_> = groups.split('-').collect();
        ensure!(
            groups.len() == 4
                && groups
                    .iter()
                    .all(|group| group.len() == 4
                        && group.bytes().all(|c| c.is_ascii_alphanumeric())),
            "请输入有效的陶瓦房间码"
        );
        Ok(Self::Guest(code))
    }
}

pub struct Room {
    child: Child,
    directory: TempDir,
    agent: ureq::Agent,
    base: Option<Url>,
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
        let name = format!("terracotta-{VERSION}-linux-{arch}");
        let archive = cache.join(format!("{name}-pkg.tar.gz"));
        let packed = cached_archive(&archive, size, digest)?;
        let directory = tempfile::Builder::new()
            .prefix("session-")
            .tempdir_in(cache)?;
        let executable = directory.path().join(&name);
        let mut tar = tar::Archive::new(GzDecoder::new(packed.as_slice()));
        let mut member = tar
            .entries()?
            .next()
            .context("陶瓦归档中没有可执行文件")??;
        ensure!(
            member.path()? == Path::new(&name)
                && member.header().entry_type().is_file()
                && member.size() <= 64 * 1024 * 1024,
            "陶瓦归档的文件无效"
        );
        let mut file = File::create(&executable)?;
        io::copy(&mut member, &mut file)?;
        file.set_permissions(fs::Permissions::from_mode(0o700))?;
        drop(file);

        let info = directory.path().join("port.json");
        let child = Command::new(&executable)
            .arg("--hmcl")
            .arg(&info)
            .env("TMPDIR", directory.path().canonicalize()?)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("启动陶瓦联机进程")?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .into();
        let mut session = Self {
            child,
            directory,
            agent,
            base: None,
        };
        session.handshake()?;
        let base = session.base.as_ref().context("陶瓦控制接口未就绪")?;
        let route = match mode {
            Mode::Host => "state/scanning",
            Mode::Guest(_) => "state/guesting",
        };
        let mut url = base.join(route)?;
        url.query_pairs_mut().append_pair("player", player);
        if let Mode::Guest(code) = mode {
            url.query_pairs_mut().append_pair("room", &code);
        }
        session
            .agent
            .get(url.as_str())
            .call()
            .context("启动陶瓦房间")?;
        Ok(session)
    }

    fn handshake(&mut self) -> Result<()> {
        let info = self.directory.path().join("port.json");
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match fs::read(&info) {
                Ok(bytes) => {
                    let ready: Handshake = serde_json::from_slice(&bytes)?;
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
        let state: RoomState = self.json(&base.join("state/")?)?;
        if let RoomState::GuestOk { url, .. } = &state {
            let address: IpAddr = url.host().parse()?;
            ensure!(address.is_loopback(), "陶瓦返回了无效的本地转发地址");
        }
        Ok(state)
    }

    fn json<T: serde::de::DeserializeOwned>(&self, url: &Url) -> Result<T> {
        let mut response = self.agent.get(url.as_str()).call()?;
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(65537)
            .read_to_end(&mut body)?;
        ensure!(body.len() <= 65536, "陶瓦控制接口响应过大");
        Ok(serde_json::from_slice(&body)?)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        if let Some(base) = &self.base
            && let Ok(url) = base.join("state/ide")
        {
            let _ = self.agent.get(url.as_str()).call();
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            // The session is started in its own process group. Stop EasyTier as
            // well if the local control endpoint failed to close it.
            let _ = unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
            let _ = self.child.wait();
        }
    }
}

fn cached_archive(path: &Path, length: u64, digest: &str) -> Result<Vec<u8>> {
    let verified = |bytes: &[u8]| {
        bytes.len() as u64 == length && format!("{:x}", Sha256::digest(bytes)) == digest
    };
    let mut bytes = Vec::with_capacity(length as usize + 1);
    match File::open(path) {
        Ok(file) => {
            file.take(length + 1).read_to_end(&mut bytes)?;
            if verified(&bytes) {
                return Ok(bytes);
            }
            bytes.clear();
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let parent = path.parent().context("陶瓦缓存目录无效")?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("陶瓦下载名称无效")?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(4)
        .timeout_global(Some(Duration::from_secs(90)))
        .user_agent(concat!("BambooLauncher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    agent
        .get(format!("{RELEASE}/{name}"))
        .call()
        .context("下载陶瓦联机组件")?
        .body_mut()
        .as_reader()
        .take(length + 1)
        .read_to_end(&mut bytes)?;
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
    #[ignore = "launches the pinned Terracotta binary using its local HTTP API"]
    fn official_sidecar_transitions_to_lan_scanning() -> Result<()> {
        let package_file = std::env::var_os("BAMBOO_TEST_TERRACOTTA_ARCHIVE")
            .context("Provide the pinned Terracotta archive")?;
        let directory = tempfile::tempdir()?;
        let (arch, _, _) = package().context("No upstream binary for this platform")?;
        fs::copy(
            package_file,
            directory
                .path()
                .join(format!("terracotta-{VERSION}-linux-{arch}-pkg.tar.gz")),
        )?;
        let mut room = Room::start(directory.path(), Mode::Host, "BambooQA")?;
        let pid = room.child.id();
        assert_eq!(room.state()?, RoomState::HostScanning);
        drop(room);
        assert!(!Path::new("/proc").join(pid.to_string()).exists());
        Ok(())
    }
}
