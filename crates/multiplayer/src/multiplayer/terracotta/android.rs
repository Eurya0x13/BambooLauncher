use std::path::Path;

use anyhow::{Result, bail};
use serde::Deserialize;

use super::{Mode, RoomState};

pub fn supported() -> bool {
    cfg!(target_arch = "aarch64")
}

pub struct Room;

fn request(operation: &str, code: &str, player: &str) -> Result<RoomState> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Reply {
        Error { error: String },
        State(RoomState),
    }
    let json = bamboo_platform::android::room_command(operation, code, player)?;
    match serde_json::from_str(&json)? {
        Reply::Error { error } => bail!("{error}"),
        Reply::State(state) => state.validate(),
    }
}

impl Room {
    pub fn recover() -> Result<Option<Self>> {
        match request("state", "", "")? {
            RoomState::Waiting => Ok(None),
            _ => Ok(Some(Self)),
        }
    }

    pub fn start(_: &Path, mode: Mode, player: &str) -> Result<Self> {
        match mode {
            Mode::Host => request("host", "", player)?,
            Mode::Guest(invite) => {
                let code = super::RoomInvite::share(&invite.room, &invite.nodes);
                request("guest", code.as_deref().unwrap_or(&invite.room), player)?
            }
        };
        Ok(Self)
    }

    pub fn state(&mut self) -> Result<RoomState> {
        request("state", "", "")
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = request("stop", "", "");
    }
}
