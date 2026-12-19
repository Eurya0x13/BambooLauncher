use std::net::IpAddr;

use anyhow::{Result, ensure};
use serde::Deserialize;
use url::Url;

#[cfg_attr(
    target_os = "android",
    expect(
        dead_code,
        reason = "The Android room service compiles this same module and owns host peer discovery."
    )
)]
mod invite;
pub use invite::RoomInvite;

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
        #[serde(default)]
        invitation: Option<String>,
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
    Guest(RoomInvite),
}

impl Mode {
    pub fn join(input: &str) -> Result<Self> {
        RoomInvite::parse(input)
            .map(Self::Guest)
            .map_err(anyhow::Error::msg)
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

#[cfg(test)]
mod tests {
    use super::invite::connected_nodes;
    use serde_json::json;

    #[test]
    fn invitations_use_the_connected_public_transport() {
        let pair = |public, client, closed, kind, remote| {
            json!({
                "route":{"feature_flag":{"is_public_server":public}},
                "peer":{"conns":[{"is_client":client,"is_closed":closed,"tunnel":{
                    "tunnel_type":kind,"remote_addr":{"url":remote}}}]}
            })
        };
        let directory = "https://directory.example.org/node2";
        let live = pair(
            true,
            true,
            false,
            "BodyUrls-wss://relay.example.org/",
            directory,
        );
        let peers = json!([
            live,
            live,
            pair(true, true, false, "tcp", "tcp://1.2.3.4:11010"),
            pair(true, false, false, "tcp", "tcp://1.2.3.5:11010"),
            pair(false, true, false, "tcp", "tcp://1.2.3.6:11010"),
            pair(true, true, true, "tcp", "tcp://1.2.3.7:11010"),
            pair(true, true, false, "Unknown", directory)
        ]);

        assert_eq!(
            connected_nodes(&peers),
            ["tcp://1.2.3.4:11010", "wss://relay.example.org/"]
        );
    }
}
