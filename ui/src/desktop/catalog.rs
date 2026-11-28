use serde::{Deserialize, Serialize};

use crate::minecraft::modrinth::ContentKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum VersionKind {
    Release,
    Snapshot,
    April,
    Legacy,
}

impl VersionKind {
    pub(super) const ALL: [Self; 4] = [Self::Release, Self::Snapshot, Self::April, Self::Legacy];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Release => tr!("正式版"),
            Self::Snapshot => tr!("快照版"),
            Self::April => tr!("愚人节版"),
            Self::Legacy => tr!("远古版本"),
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Release => "desktop/version-release.png",
            Self::Snapshot => "desktop/version-snapshot.png",
            Self::April => "desktop/version-april.png",
            Self::Legacy => "desktop/version-legacy.png",
        }
    }
}

pub(super) use crate::minecraft::Loader;

pub(super) fn loader_icon(loader: Loader) -> Option<&'static str> {
    match loader {
        Loader::Vanilla | Loader::OptiFine | Loader::LiteLoader => None,
        Loader::Fabric => Some("desktop/loader-fabric.png"),
        Loader::Forge => Some("desktop/loader-forge.png"),
        Loader::NeoForge => Some("desktop/loader-neoforge.png"),
        Loader::Quilt => Some("desktop/loader-quilt.png"),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ResourceKind {
    #[default]
    Pack,
    Mod,
    Texture,
    Shader,
    Data,
    World,
}

impl ResourceKind {
    pub(super) const ALL: [Self; 6] = [
        Self::Pack,
        Self::Mod,
        Self::Texture,
        Self::Shader,
        Self::Data,
        Self::World,
    ];
    pub(super) const CONTENT: [Self; 4] = [Self::Texture, Self::Shader, Self::Data, Self::World];

    pub(super) fn downloadable_content(self) -> Option<ContentKind> {
        match self {
            Self::Texture => Some(ContentKind::ResourcePack),
            Self::Shader => Some(ContentKind::Shader),
            Self::Data => Some(ContentKind::DataPack),
            _ => None,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pack => tr!("整合包"),
            Self::Mod => tr!("模组"),
            Self::Texture => tr!("材质包"),
            Self::Shader => tr!("光影"),
            Self::Data => tr!("数据包"),
            Self::World => tr!("世界存档"),
        }
    }

    pub(super) fn install_action(self) -> &'static str {
        match self {
            Self::Pack => tr!("安装为新实例"),
            Self::Mod => tr!("安装到实例"),
            Self::Texture | Self::Shader => tr!("添加到实例"),
            Self::Data => tr!("添加到存档"),
            Self::World => tr!("导入到实例"),
        }
    }

    pub(super) fn content_hint(self) -> &'static str {
        match self {
            Self::Texture => tr!("在游戏内的「资源包」设置中启用。"),
            Self::Shader => tr!("在游戏内启用光影。资源包格式的光影从「资源包」设置中启用。"),
            Self::Data => tr!("这里显示所选存档的数据包。"),
            Self::World => tr!("在游戏内的「单人游戏」中打开世界存档。"),
            Self::Pack | Self::Mod => "",
        }
    }
}

impl From<ContentKind> for ResourceKind {
    fn from(kind: ContentKind) -> Self {
        match kind {
            ContentKind::ResourcePack => Self::Texture,
            ContentKind::Shader => Self::Shader,
            ContentKind::DataPack => Self::Data,
        }
    }
}
