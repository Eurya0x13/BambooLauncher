use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::Image;

use bamboo_account::account::store::Accounts;
use bamboo_instance::settings::InstanceOptions;
use bamboo_modrinth::modrinth::{
    ContentRecord, ModFingerprints, ModRecord, ModVersionCheck, PackRecord,
};
use bamboo_world::world::WorldRecord;

use super::catalog::{Loader, ResourceKind, VersionKind};

pub use bamboo_ui_types::{Account, AccountKind, ItemId};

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
    pub home_scene: Option<String>,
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
            home_scene: None,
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

    fn copy_content_from(&mut self, source: &Self) {
        self.mods.clone_from(&source.mods);
        self.assets.clone_from(&source.assets);
        self.worlds.clone_from(&source.worlds);
    }

    fn updatable_mods(&self) -> impl Iterator<Item = &InstalledMod> {
        let mods = if self.mod_updates.results.is_empty() {
            &[]
        } else {
            self.mods.as_slice()
        };

        mods.iter()
            .filter(|item| self.mod_updates.available(item).is_some())
    }

    pub fn has_mod_updates(&self) -> bool {
        self.updatable_mods().next().is_some()
    }

    pub fn available_mod_updates(&self) -> usize {
        self.updatable_mods().count()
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

    /// Keep the other installed instances in library order without cloning the source lists.
    fn split_shared_instance(
        &mut self,
        id: ItemId,
    ) -> Option<(&mut Instance, impl Iterator<Item = &mut Instance>)> {
        let index = self.instances.iter().position(|item| item.id == id)?;
        let (before, rest) = self.instances.split_at_mut(index);
        let (item, after) = rest.split_first_mut()?;
        item.shared_directory.as_ref()?;

        let installed = before
            .iter_mut()
            .chain(after)
            .filter(move |other| other.id != id && other.directory.is_some());
        Some((item, installed))
    }

    pub fn inherit_shared_content(&mut self, id: ItemId) -> bool {
        let Some((target, mut others)) = self.split_shared_instance(id) else {
            return true;
        };
        let Some(source) = others.find(|item| item.shared_directory == target.shared_directory)
        else {
            return false;
        };

        target.copy_content_from(source);
        true
    }

    pub fn sync_shared_content(&mut self, id: ItemId) -> Option<PathBuf> {
        let (source, others) = self.split_shared_instance(id)?;
        for target in others.filter(|item| item.shared_directory == source.shared_directory) {
            target.copy_content_from(source);
            target.mod_updates.invalidate();
        }

        source.shared_directory.clone()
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

#[cfg(test)]
#[path = "../../../test/ui/desktop/model.rs"]
mod tests;
