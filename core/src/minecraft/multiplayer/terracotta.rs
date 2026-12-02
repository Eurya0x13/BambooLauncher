use std::net::IpAddr;

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

use super::ServerAddress;

#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::{Room, supported};
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::{Room, supported};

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
        let mut groups = groups.split('-');
        let mut digits = [0u8; 16];
        const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";
        for chunk in digits.chunks_exact_mut(4) {
            let group = groups
                .next()
                .filter(|s| s.len() == 4)
                .context("请输入有效的陶瓦房间码")?;
            for (digit, c) in chunk.iter_mut().zip(group.bytes()) {
                let c = match c {
                    b'I' => b'1',
                    b'O' => b'0',
                    _ => c,
                };
                *digit = ALPHABET
                    .iter()
                    .position(|&symbol| symbol == c)
                    .context("请输入有效的陶瓦房间码")? as u8;
            }
        }
        // Terracotta encodes the least significant base-34 digit first.
        let checksum = digits.iter().rev().fold(0u16, |remainder, &digit| {
            (remainder * 34 + u16::from(digit)) % 7
        });
        ensure!(
            groups.next().is_none() && checksum == 0,
            "请输入有效的陶瓦房间码"
        );
        Ok(Self::Guest(code))
    }
}

impl RoomState {
    fn validate(self) -> Result<Self> {
        if let Self::GuestOk { url, .. } = &self {
            let address: IpAddr = url.host().parse()?;
            ensure!(address.is_loopback(), "陶瓦返回了无效的本地转发地址");
        }
        Ok(self)
    }
}
