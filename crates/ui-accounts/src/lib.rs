#[macro_use]
extern crate bamboo_i18n;

mod avatar;
pub use avatar::{head, invalidate};

pub mod layout;

use bamboo_design::design_system::StatusTone;
use bamboo_ui_types::ItemId;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Checking,
    Ready,
    Unavailable,
    Reauthorize,
}

impl SessionState {
    pub fn label(self) -> (&'static str, StatusTone) {
        match self {
            Self::Checking => (tr!("正在恢复登录…"), StatusTone::Active),
            Self::Ready => (tr!("已登录"), StatusTone::Success),
            Self::Unavailable => (tr!("暂时无法验证登录"), StatusTone::Warning),
            Self::Reauthorize => (tr!("登录已失效"), StatusTone::Warning),
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Add,
    Select(ItemId),
    Appearance(ItemId),
    Rename(ItemId),
    Retry(ItemId),
    Remove(ItemId),
    Login(ItemId, Uuid, Option<String>),
}
