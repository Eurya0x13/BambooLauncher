#[macro_use]
extern crate bamboo_i18n;

use bamboo_i18n as i18n;
use serde::{Deserialize, Serialize};

pub mod game_directory;
pub mod manifest;
pub mod settings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Loader {
    #[default]
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
    Quilt,
    OptiFine,
    LiteLoader,
}

impl Loader {
    pub const ALL: [Self; 7] = [
        Self::Vanilla,
        Self::Fabric,
        Self::Forge,
        Self::NeoForge,
        Self::Quilt,
        Self::OptiFine,
        Self::LiteLoader,
    ];

    pub fn installable() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(|loader| {
            !cfg!(target_os = "android") || !matches!(loader, Self::OptiFine | Self::LiteLoader)
        })
    }

    pub fn label(self) -> &'static str {
        tr!(self.source_label())
    }

    pub fn source_label(self) -> &'static str {
        match self {
            Self::Vanilla => "原版",
            Self::Fabric => "Fabric",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
            Self::Quilt => "Quilt",
            Self::OptiFine => "OptiFine",
            Self::LiteLoader => "LiteLoader",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct LoaderSelection {
    pub loader: Loader,
    pub build: String,
    pub java: Option<u8>,
}
