pub(crate) mod agent;
pub mod external;
pub mod head;
pub mod microsoft;
pub mod skin;
pub mod store;

use anyhow::{Result, bail};
use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};
use uuid::{Builder, Uuid};

#[derive(Debug, Deserialize, Serialize)]
pub struct OfflineProfile {
    pub name: String,
    pub uuid: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<skin::Skin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape: Option<Uuid>,
}

impl OfflineProfile {
    pub fn new(name: &str) -> Result<Self> {
        let name = name.trim();
        if let Some(error) = offline_name_error(name) {
            bail!("{error}");
        }

        // Match Java's nameUUIDFromBytes for Minecraft offline profiles.
        let mut hash = Md5::new();
        hash.update(b"OfflinePlayer:");
        hash.update(name.as_bytes());

        Ok(Self {
            name: name.to_owned(),
            skin: None,
            cape: None,
            uuid: Builder::from_md5_bytes(hash.finalize().into()).into_uuid(),
        })
    }
}

pub fn offline_name_error(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some(tr!("请输入玩家名称。"))
    } else if name.chars().count() > 32 {
        Some(tr!("玩家名称最多可用 32 个字符。"))
    } else if name.chars().any(char::is_control) {
        Some(tr!("玩家名称不能包含控制字符。"))
    } else {
        None
    }
}
