use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::Image;
use uuid::Uuid;

use bamboo_account::account::store::Accounts;
use bamboo_instance::settings::InstanceOptions;
use bamboo_modrinth::modrinth::{
    ContentRecord, ModFingerprints, ModRecord, ModVersionCheck, PackRecord,
};
use bamboo_world::world::WorldRecord;

use super::catalog::{Loader, ResourceKind, VersionKind};

pub type ItemId = u64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum InstanceIcon {
    #[default]
    Auto,
    Bamboo,
    Block(VersionKind),
    Custom(Arc<Image>),
}

impl InstanceIcon {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => tr!("自动选择"),
            Self::Bamboo => tr!("方块竹林"),
            Self::Block(VersionKind::Release) => tr!("草方块"),
            Self::Block(VersionKind::Legacy) => tr!("基岩"),
            Self::Block(VersionKind::Snapshot) => tr!("命令方块"),
            Self::Block(VersionKind::April) => tr!("毒马铃薯块"),
            Self::Custom(_) => tr!("自定义图标"),
        }
    }
}

pub struct Instance {
    pub id: ItemId,
    pub name: String,
    pub version: String,
    pub version_kind: Option<VersionKind>,
    pub java_requirement: Option<u8>,
    pub directory: Option<PathBuf>,
    pub shared_directory: Option<PathBuf>,
    pub launch_version: Option<String>,
    pub loader: Loader,
    pub build: Option<String>,
    pub options: InstanceOptions,
    pub cover: Option<&'static str>,
    pub icon: InstanceIcon,
    pub pack: Option<InstalledPack>,
    pub mods: Vec<InstalledMod>,
    pub mod_updates: ModUpdates,
    pub assets: Vec<InstalledAsset>,
    pub worlds: Vec<WorldSave>,
}

impl Instance {
    pub fn new(
        id: ItemId,
        name: String,
        version: String,
        loader: Loader,
        build: Option<String>,
    ) -> Self {
        Self {
            id,
            name,
            version,
            version_kind: None,
            java_requirement: None,
            directory: None,
            shared_directory: None,
            launch_version: None,
            loader,
            build,
            options: InstanceOptions::default(),
            cover: None,
            icon: InstanceIcon::default(),
            pack: None,
            mods: Vec::new(),
            mod_updates: ModUpdates::default(),
            assets: Vec::new(),
            worlds: Vec::new(),
        }
    }

    pub fn kind(&self) -> Option<VersionKind> {
        self.version_kind
    }

    pub fn required_java(&self) -> Option<u8> {
        self.java_requirement
    }

    pub fn content_directory(&self) -> Option<&Path> {
        self.directory.as_ref()?;

        self.shared_directory
            .as_deref()
            .or(self.directory.as_deref())
    }

    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.kind()
            .map(VersionKind::label)
            .into_iter()
            .chain(self.pack.as_ref().map(|_| ResourceKind::Pack.label()))
    }

    /// Count the category and borrow up to two names without a second pass.
    pub fn content_summary(&self, kind: ResourceKind) -> (usize, [&str; 2]) {
        let mut names = [""; 2];
        let count = if kind == ResourceKind::World {
            for (slot, world) in names.iter_mut().zip(&self.worlds) {
                *slot = &world.record.name;
            }

            self.worlds.len()
        } else {
            let mut count = 0;
            for asset in &self.assets {
                if ResourceKind::from(asset.record.kind) == kind {
                    if let Some(slot) = names.get_mut(count) {
                        *slot = &asset.record.name;
                    }

                    count += 1;
                }
            }

            count
        };

        (count, names)
    }

    pub fn available_mod_updates(&self) -> usize {
        self.mods
            .iter()
            .filter(|item| self.mod_updates.available(item).is_some())
            .count()
    }
}

pub struct InstalledPack {
    pub record: PackRecord,
    pub icon: Option<Arc<Image>>,
}

#[derive(Clone)]
pub struct InstalledMod {
    pub id: ItemId,
    pub record: ModRecord,
    pub enabled: bool,
}

#[derive(Default)]
pub enum ModCheckState {
    #[default]
    Idle,
    Checking(String),
    Complete,
}

pub enum ModCheckResult {
    Identified(ModVersionCheck),
    Unidentified,
    Failed(String),
}

#[derive(Default)]
pub struct ModUpdates {
    pub state: ModCheckState,
    pub results: HashMap<String, ModCheckResult>,
    pub fingerprints: ModFingerprints,
    pub revision: u64,
}

impl ModUpdates {
    pub fn identified(&self, item: &InstalledMod) -> Option<&ModVersionCheck> {
        match self.results.get(&item.record.filename)? {
            ModCheckResult::Identified(check) => Some(check),
            _ => None,
        }
    }

    pub fn available(&self, item: &InstalledMod) -> Option<&str> {
        self.identified(item)?
            .available
            .as_deref()
            .map(|version| version.version_number.as_str())
    }

    pub fn invalidate(&mut self) {
        self.revision += 1;
        self.results.clear();
        self.state = ModCheckState::Idle;
    }
}

#[derive(Clone)]
pub struct InstalledAsset {
    pub id: ItemId,
    pub record: ContentRecord,
}

#[derive(Clone)]
pub struct WorldSave {
    pub id: ItemId,
    pub record: WorldRecord,
}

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

pub struct Library {
    pub instances: Vec<Instance>,
    pub accounts: Vec<Account>,
    pub home: Option<ItemId>,
    pub local_game_versions: HashSet<String>,
    pub active_account: Option<ItemId>,
    next_id: ItemId,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            accounts: Vec::new(),
            home: None,
            local_game_versions: HashSet::new(),
            active_account: None,
            next_id: 1,
        }
    }
}

impl Library {
    pub fn allocate_id(&mut self) -> ItemId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn instance(&self, id: ItemId) -> Option<&Instance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub fn instance_mut(&mut self, id: ItemId) -> Option<&mut Instance> {
        self.instances.iter_mut().find(|instance| instance.id == id)
    }

    pub fn inherit_shared_content(&mut self, id: ItemId) -> bool {
        let Some(path) = self
            .instance(id)
            .and_then(|instance| instance.shared_directory.as_ref())
        else {
            return true;
        };

        if let Some(source) = self.instances.iter().find(|instance| {
            instance.id != id
                && instance.directory.is_some()
                && instance.shared_directory.as_ref() == Some(path)
        }) {
            let contents = (
                source.mods.clone(),
                source.assets.clone(),
                source.worlds.clone(),
            );
            let target = self.instance_mut(id).expect("shared instance");
            (target.mods, target.assets, target.worlds) = contents;
            return true;
        }

        false
    }

    pub fn sync_shared_content(&mut self, id: ItemId) -> Option<PathBuf> {
        let instance = self.instance(id)?;
        let path = instance.shared_directory.clone()?;
        let (mods, assets, worlds) = (
            instance.mods.clone(),
            instance.assets.clone(),
            instance.worlds.clone(),
        );

        for inner in &mut self.instances {
            if inner.id != id
                && inner.directory.is_some()
                && inner.shared_directory.as_ref() == Some(&path)
            {
                inner.mods.clone_from(&mods);
                inner.assets.clone_from(&assets);
                inner.worlds.clone_from(&worlds);
                inner.mod_updates.invalidate();
            }
        }

        Some(path)
    }

    pub fn selected_account(&self) -> Option<&Account> {
        let id = self.active_account?;
        self.accounts.iter().find(|account| account.id == id)
    }

    pub fn restore_accounts(&mut self, saved: Accounts) {
        let ids: HashMap<_, _> = std::mem::take(&mut self.accounts)
            .into_iter()
            .map(|account| (account.uuid, account.id))
            .collect();
        let profiles = saved
            .profiles
            .into_iter()
            .map(|profile| (profile.uuid, profile.name, AccountKind::Offline, None))
            .chain(
                saved
                    .microsoft
                    .into_iter()
                    .map(|profile| (profile.uuid, profile.name, AccountKind::Microsoft, None)),
            )
            .chain(saved.external.into_iter().map(|a| {
                (
                    a.key(),
                    a.profile.name,
                    AccountKind::External,
                    Some(a.server),
                )
            }));
        self.accounts = profiles
            .map(|(uuid, name, kind, server)| Account {
                id: ids
                    .get(&uuid)
                    .copied()
                    .unwrap_or_else(|| self.allocate_id()),
                name,
                uuid,
                kind,
                server,
            })
            .collect();
        self.active_account = self
            .accounts
            .iter()
            .find(|account| Some(account.uuid) == saved.active)
            .map(|account| account.id);
    }
}
