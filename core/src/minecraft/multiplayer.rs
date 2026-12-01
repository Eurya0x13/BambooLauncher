use std::{
    fmt,
    io::{Read, Write},
    net::{IpAddr, Ipv6Addr, TcpStream, ToSocketAddrs},
    str::FromStr,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
pub mod terracotta;

const PORT: u16 = 25565;
const LIMIT: i32 = 128 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ServerAddress {
    host: String,
    port: u16,
}

impl ServerAddress {
    pub(crate) fn host(&self) -> &str {
        &self.host
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }
}

impl FromStr for ServerAddress {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let value = value.trim();
        let (host, port) = if value.starts_with('[') {
            let (host, suffix) = value[1..].split_once(']').context("IPv6 地址缺少右括号")?;
            host.parse::<Ipv6Addr>().context("IPv6 地址无效")?;
            let port = if suffix.is_empty() {
                PORT
            } else {
                suffix
                    .strip_prefix(':')
                    .context("服务器端口无效")?
                    .parse()?
            };
            (host, port)
        } else if value.parse::<Ipv6Addr>().is_ok() {
            (value, PORT)
        } else if let Some((host, port)) = value.split_once(':') {
            (host, port.parse()?)
        } else {
            (value, PORT)
        };
        ensure!(port > 0, "服务器端口无效");
        ensure!(
            host.parse::<IpAddr>().is_ok()
                || (!host.is_empty()
                    && host.len() <= 253
                    && host.trim_end_matches('.').split('.').all(|label| {
                        !label.is_empty()
                            && label.len() <= 63
                            && !label.starts_with('-')
                            && !label.ends_with('-')
                            && label
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })),
            "请输入有效的服务器地址"
        );
        Ok(Self {
            host: host.to_ascii_lowercase(),
            port,
        })
    }
}

impl TryFrom<String> for ServerAddress {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self> {
        value.parse()
    }
}

impl From<ServerAddress> for String {
    fn from(value: ServerAddress) -> Self {
        value.to_string()
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]", self.host)?;
        } else {
            f.write_str(&self.host)?;
        }
        if self.port == PORT {
            Ok(())
        } else {
            write!(f, ":{}", self.port)
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ServerStatus {
    pub version: StatusVersion,
    pub players: StatusPlayers,
    #[serde(skip)]
    pub latency: Duration,
}
#[derive(Debug, Deserialize)]
pub struct StatusVersion {
    pub name: String,
}
#[derive(Debug, Deserialize)]
pub struct StatusPlayers {
    pub max: u32,
    pub online: u32,
}

pub fn status(address: &ServerAddress) -> Result<ServerStatus> {
    let start = Instant::now();
    let mut last_error = None;
    for remote in (address.host(), address.port()).to_socket_addrs()? {
        let left = TIMEOUT.saturating_sub(start.elapsed());
        if left.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&remote, left.min(Duration::from_secs(2))) {
            Ok(mut stream) => return exchange_status(&mut stream, address, start),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.map_or_else(|| anyhow::anyhow!("服务器不可达"), anyhow::Error::from))
}

fn exchange_status(
    stream: &mut TcpStream,
    address: &ServerAddress,
    start: Instant,
) -> Result<ServerStatus> {
    let mut handshake = vec![0];
    encode(-1, &mut handshake);
    encode(address.host().len() as i32, &mut handshake);
    handshake.extend(address.host().as_bytes());
    handshake.extend(address.port().to_be_bytes());
    handshake.push(1);

    let mut request = Vec::new();
    encode(handshake.len() as i32, &mut request);
    request.extend(handshake);
    request.extend([1, 0]);
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(&request)?;

    let mut response = DeadlineReader {
        stream,
        deadline: start + TIMEOUT,
    };
    let packet = decode(&mut response)?;
    ensure!((2..=LIMIT).contains(&packet), "服务器状态响应大小无效");
    let mut packet = response.take(packet as u64);
    ensure!(decode(&mut packet)? == 0, "服务器状态响应类型无效");
    let length = decode(&mut packet)?;
    ensure!(
        length > 0 && length as u64 == packet.limit(),
        "服务器状态文本大小无效"
    );
    let mut json = vec![0; length as usize];
    packet.read_exact(&mut json)?;
    let mut status: ServerStatus = serde_json::from_slice(&json)?;
    status.latency = start.elapsed();
    Ok(status)
}

struct DeadlineReader<'a> {
    stream: &'a mut TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

fn encode(value: i32, into: &mut Vec<u8>) {
    let mut value = value as u32;
    while value >= 128 {
        into.push(value as u8 | 0x80);
        value >>= 7;
    }
    into.push(value as u8);
}

fn decode(reader: &mut impl Read) -> Result<i32> {
    let mut value = 0;
    for shift in (0..35).step_by(7) {
        let mut byte = [0];
        reader.read_exact(&mut byte)?;
        let byte = byte[0];
        ensure!(shift != 28 || byte <= 0x0f, "VarInt 超出范围");
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value as i32);
        }
    }
    unreachable!("the fifth byte cannot continue")
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/multiplayer.rs"]
mod tests;
