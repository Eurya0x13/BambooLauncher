#[macro_use]
extern crate bamboo_i18n;

use uuid::Uuid;

pub type ItemId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountKind {
    Microsoft,
    Offline,
    External,
}

impl AccountKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Microsoft => tr!("微软登录"),
            Self::Offline => tr!("离线账户"),
            Self::External => tr!("外置登录"),
        }
    }
}

pub struct Account {
    pub id: ItemId,
    pub name: String,
    pub uuid: Uuid,
    pub kind: AccountKind,
    pub server: Option<String>,
}

impl Account {
    pub fn description(&self) -> String {
        match &self.server {
            Some(host) => format!("{} - {host}", self.kind.label()),
            None => self.kind.label().to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Instances,
    ExportInstances,
    PackUpdate(ItemId),
    Detail(ItemId),
    Create,
    Resources,
    Multiplayer,
    Download(ItemId),
    Launch(ItemId),
    Settings,
    Accounts,
    Skins,
}

impl Route {
    pub fn title(self) -> &'static str {
        match self {
            Self::Home => tr!("首页"),
            Self::Instances => tr!("实例"),
            Self::ExportInstances => tr!("导出整合包"),
            Self::PackUpdate(_) => tr!("更新整合包"),
            Self::Detail(_) => tr!("实例详情"),
            Self::Create => tr!("新建实例"),
            Self::Resources => tr!("资源"),
            Self::Multiplayer => tr!("多人联机"),
            Self::Download(_) => tr!("下载"),
            Self::Launch(_) => tr!("游戏启动"),
            Self::Settings => tr!("设置"),
            Self::Accounts => tr!("账户管理"),
            Self::Skins => tr!("皮肤库"),
        }
    }

    pub fn is_main_page(self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Instances
                | Self::Resources
                | Self::Multiplayer
                | Self::Settings
                | Self::Accounts
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailTab {
    #[default]
    Overview,
    Mods,
    Content,
    Settings,
    Tools,
    Logs,
}

impl DetailTab {
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Mods,
        Self::Content,
        Self::Settings,
        Self::Tools,
        Self::Logs,
    ];
    pub const LABELS: [&'static str; 6] =
        ["概览", "模组管理", "内容管理", "实例设置", "工具", "日志"];
}
