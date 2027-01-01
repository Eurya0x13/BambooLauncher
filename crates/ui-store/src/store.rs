mod content;
#[cfg(test)]
#[path = "../../../test/support/storage_fault.rs"]
mod faults;
#[cfg(not(target_os = "android"))]
pub mod incoming;
mod mods;
mod pack_update;
pub mod restore;
mod shared_game;
mod transfer;
mod worlds;

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{Image, ImageFormat};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::minecraft::{
    self, InstalledVersion, LoaderSelection,
    modrinth::{ModRecord, PackRecord},
    settings::{GameLocation, GlobalSettings, InstanceOptions, JavaChoice},
};

use super::{
    catalog::{Loader, VersionKind},
    model::{
        InstalledAsset, InstalledMod, InstalledPack, Instance, InstanceIcon, Library, WorldSave,
    },
};

pub use content::{install_content, installed_content, remove_content};
#[cfg(any(target_os = "linux", target_os = "android"))]
pub use mods::deduplicate;
pub use mods::{
    commit_mod_repair, commit_mod_updates, install_mods, mod_updates_committed, remove_mod,
    set_mod_enabled,
};
pub use pack_update::{commit_pack_update, pack_update_pending};
pub use transfer::{CopyOptions, copy_instance, finish_migration};
pub use worlds::{install_world, installed_worlds, rename_world};

const CONFIG_FILE: &str = "instance.json";
const GLOBAL_SETTINGS_FILE: &str = "game-settings.json";
const HOME_INSTANCE_FILE: &str = "home-instance.json";

pub fn save_home_instance(instance: &Instance) -> Result<()> {
    let directory = instance
        .directory
        .as_deref()
        .context(tr!("实例还未安装完成"))?;
    save_home_directory(directory)
}

pub fn save_home_directory(directory: &Path) -> Result<()> {
    let private = minecraft::private_data_dir()?;
    fs::create_dir_all(&private)?;
    write(&private.join(HOME_INSTANCE_FILE), &directory)
}

fn home_instance(library: &Library, preference: &Path) -> Option<super::model::ItemId> {
    let directory = File::open(preference)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, PathBuf>(BufReader::new(file)).ok());

    directory
        .and_then(|directory| {
            library
                .instances
                .iter()
                .find(|instance| instance.directory.as_ref() == Some(&directory))
        })
        .or_else(|| library.instances.first())
        .map(|instance| instance.id)
}

pub fn load_global_settings() -> Result<GlobalSettings> {
    let path = minecraft::private_data_dir()?.join(GLOBAL_SETTINGS_FILE);
    match File::open(path) {
        Ok(file) => serde_json::from_reader(BufReader::new(file)).context(tr!("解析全局游戏设置")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(GlobalSettings::default()),
        Err(error) => Err(error).context(tr!("读取全局游戏设置")),
    }
}

pub fn save_global_settings(settings: &GlobalSettings) -> Result<()> {
    minecraft::settings::jvm_arguments(&settings.game.jvm_args)?;
    let directory = minecraft::private_data_dir()?;
    fs::create_dir_all(&directory)?;
    write(&directory.join(GLOBAL_SETTINGS_FILE), settings).context(tr!("保存全局游戏设置"))
}

pub fn shared_directory() -> Result<PathBuf> {
    Ok(minecraft::data_dir()?.join("shared-game"))
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Record {
    name: String,
    version: String,
    kind: Option<VersionKind>,
    required_java: Option<u8>,
    #[serde(default)]
    loader: Loader,
    build: Option<String>,
    launch_version: Option<String>,
    #[serde(default, skip_serializing)]
    jvm: Option<u8>,
    #[serde(default, skip_serializing)]
    args: String,
    #[serde(default)]
    options: Option<InstanceOptions>,
    #[serde(default)]
    game_location: GameLocation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home_scene: Option<String>,
    icon: SavedIcon,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pack: Option<SavedPack>,
}

#[derive(Clone, Deserialize, Serialize)]
struct SavedPack {
    #[serde(flatten)]
    record: PackRecord,
    icon: Option<Vec<u8>>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SavedIcon {
    Auto,
    Bamboo,
    Block(VersionKind),
    Png(Vec<u8>),
}

impl From<&InstanceIcon> for SavedIcon {
    fn from(icon: &InstanceIcon) -> Self {
        match icon {
            InstanceIcon::Auto => Self::Auto,
            InstanceIcon::Bamboo => Self::Bamboo,
            InstanceIcon::Block(kind) => Self::Block(*kind),
            InstanceIcon::Custom(image) => Self::Png(image.bytes.clone()),
        }
    }
}

impl From<SavedIcon> for InstanceIcon {
    fn from(icon: SavedIcon) -> Self {
        match icon {
            SavedIcon::Auto => Self::Auto,
            SavedIcon::Bamboo => Self::Bamboo,
            SavedIcon::Block(kind) => Self::Block(kind),
            SavedIcon::Png(bytes) => {
                Self::Custom(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
            }
        }
    }
}

impl Record {
    pub fn new(instance: &Instance) -> Self {
        Self {
            name: instance.name.clone(),
            version: instance.version.clone(),
            kind: instance.kind(),
            required_java: instance.required_java(),
            loader: instance.loader,
            build: instance.build.clone(),
            launch_version: instance.launch_version.clone(),
            jvm: None,
            args: String::new(),
            options: Some(instance.options.clone()),
            game_location: if instance.shared_directory.is_some() {
                GameLocation::Shared
            } else {
                GameLocation::Isolated
            },
            home_scene: instance.home_scene.clone(),
            icon: SavedIcon::from(&instance.icon),
            pack: instance.pack.as_ref().map(|pack| SavedPack {
                record: pack.record.clone(),
                icon: pack.icon.as_ref().map(|image| image.bytes.clone()),
            }),
        }
    }

    pub fn into_instance(self, id: super::model::ItemId) -> Result<Instance> {
        let mut instance = Instance::new(id, self.name, self.version, self.loader, self.build);
        instance.version_kind = self.kind;
        instance.java_requirement = self.required_java;
        instance.launch_version = self.launch_version;
        instance.options = self.options.unwrap_or_else(|| InstanceOptions {
            java: self.jvm.map(JavaChoice::Major),
            jvm_args: (!self.args.trim().is_empty()).then_some(self.args),
            ..InstanceOptions::default()
        });

        if self.game_location == GameLocation::Shared {
            instance.shared_directory = Some(shared_directory()?);
        }

        instance.home_scene = self.home_scene;
        instance.icon = self.icon.into();
        instance.pack = self.pack.map(|pack| InstalledPack {
            record: pack.record,
            icon: pack
                .icon
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes))),
        });

        Ok(instance)
    }
}

pub fn load_library() -> Result<(Library, usize)> {
    let private = minecraft::private_data_dir()?;
    let data = minecraft::data_dir();
    if let Err(error) = &data {
        log::warn!("Game data directory: {error:#}");
    }

    load_library_from(&private, data.ok().as_deref())
}

fn load_library_from(private: &Path, data: Option<&Path>) -> Result<(Library, usize)> {
    let mut library = Library::default();
    let home = private.join(HOME_INSTANCE_FILE);
    let roots = std::iter::once(private).chain(data.filter(|root| *root != private));
    let shared_ready = data.is_some_and(|root| {
        let shared = root.join("shared-game");
        let result = shared_game::recover(&shared).and_then(|()| restore::recover(&shared));
        if let Err(error) = result {
            log::warn!("Shared game recovery: {error:#}");
            return false;
        }

        true
    });
    let mut failed = 0;
    let mut saved = Vec::new();

    for root in roots {
        let path = root.join("instances");
        let entries = match fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            #[cfg(target_os = "android")]
            Err(error) => {
                log::warn!("读取 {}: {error}", path.display());
                failed += 1;
                continue;
            }
            #[cfg(not(target_os = "android"))]
            Err(error) => return Err(error).with_context(|| tr_format!("读取 {}", path.display())),
        };

        for entry in entries {
            let Ok(entry) = entry else {
                failed += 1;
                continue;
            };

            if !entry.file_type().is_ok_and(|kind| kind.is_dir())
                || !entry.file_name().to_string_lossy().starts_with("instance-")
            {
                continue;
            }

            if let Err(error) = restore::recover(&entry.path()) {
                log::warn!("Rollback recovery: {error:#}");
                failed += 1;
                continue;
            }

            if let Err(error) = pack_update::recover_pack_update(&entry.path()) {
                log::warn!(
                    "Pack update recovery for {}: {error:#}",
                    entry.path().display()
                );
                failed += 1;
                continue;
            }

            let file = match File::open(entry.path().join(CONFIG_FILE)) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            };
            let time = file
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok();

            match serde_json::from_reader::<_, Record>(BufReader::new(file)) {
                Ok(record) => saved.push((time, entry.path(), record)),
                Err(_) => failed += 1,
            }
        }
    }

    saved.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    for (_, path, record) in saved {
        let id = library.allocate_id();
        if !shared_ready && record.game_location == GameLocation::Shared {
            failed += 1;
            continue;
        }

        let mut instance = record.into_instance(id)?;

        if instance.launch_version.is_none() {
            instance.launch_version = Some(instance.version.clone());
        }

        instance.directory = Some(path);

        if let Some(shared) = instance.shared_directory.as_ref().and_then(|directory| {
            library
                .instances
                .iter()
                .find(|other| other.shared_directory.as_ref() == Some(directory))
        }) {
            instance.mods = shared.mods.clone();
            instance.assets = shared.assets.clone();
            instance.worlds = shared.worlds.clone();
        } else {
            let errors = load_instance_contents(&mut instance, &mut library);
            failed += errors;
            if errors != 0
                && let Some(dir) = instance.content_directory()
                && mods::update_pending(dir).unwrap_or(true)
            {
                continue;
            }
        }

        library.instances.push(instance);
    }

    if let Some(root) = data {
        library.local_game_versions = library
            .instances
            .iter()
            .map(|item| item.version.clone())
            .collect();
        library
            .local_game_versions
            .retain(|version| minecraft::launch::has_local_game_version(root, version));
    }

    library.home = home_instance(&library, &home);

    Ok((library, failed))
}

pub fn load_instance_contents(instance: &mut Instance, library: &mut Library) -> usize {
    let Some(directory) = instance.content_directory().map(Path::to_owned) else {
        return 0;
    };

    let mut failed = 0;

    match mods::installed(&directory) {
        Ok(items) => {
            let mut ids = HashMap::with_capacity(instance.mods.len());
            for item in &instance.mods {
                // Preserve the first ID if an earlier manifest repeated a filename.
                ids.entry(item.record.filename.as_str()).or_insert(item.id);
            }

            instance.mods = items
                .into_iter()
                .map(|item| InstalledMod {
                    id: ids
                        .get(item.record.filename.as_str())
                        .copied()
                        .unwrap_or_else(|| library.allocate_id()),
                    record: item.record,
                    enabled: item.enabled,
                })
                .collect();
        }
        Err(_) => failed += 1,
    }

    let worlds = match installed_worlds(&directory) {
        Ok(worlds) => worlds,
        Err(_) => {
            failed += 1;
            return failed;
        }
    };

    match installed_content(&directory, &worlds) {
        Ok(items) => {
            instance.assets = items
                .into_iter()
                .map(|record| InstalledAsset {
                    id: instance
                        .assets
                        .iter()
                        .find(|existing| {
                            existing.record.folder == record.folder
                                && existing.record.filename == record.filename
                                && existing.record.world == record.world
                        })
                        .map_or_else(|| library.allocate_id(), |existing| existing.id),
                    record,
                })
                .collect();
        }
        Err(_) => failed += 1,
    }

    let ids: HashMap<_, _> = instance
        .worlds
        .iter()
        .map(|item| (item.record.folder.as_str(), item.id))
        .collect();
    instance.worlds = worlds
        .into_iter()
        .map(|record| WorldSave {
            id: ids
                .get(record.folder.as_str())
                .copied()
                .unwrap_or_else(|| library.allocate_id()),
            record,
        })
        .collect();
    failed
}

pub fn reload_instance_contents(library: &mut Library, id: super::model::ItemId) -> usize {
    let Some(index) = library
        .instances
        .iter()
        .position(|instance| instance.id == id)
    else {
        return 0;
    };

    let mut instance = library.instances.remove(index);
    let failed = load_instance_contents(&mut instance, library);

    instance.mod_updates.invalidate();
    library.instances.insert(index, instance);
    failed
}

pub struct PackContents<'a> {
    pub game: &'a Path,
    pub mods: &'a [ModRecord],
    pub shared_hashes: &'a HashMap<PathBuf, String>,
}

pub fn save_new_instance(
    instance: &Instance,
    version: &minecraft::InstalledVersion,
    contents: Option<PackContents<'_>>,
    destination: &Path,
) -> Result<PathBuf> {
    ensure!(!destination.try_exists()?, "目标实例目录已存在");
    let root = minecraft::data_dir()?.join("instances");
    fs::create_dir_all(&root).with_context(|| tr_format!("创建 {}", root.display()))?;
    let directory = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&root)?;
    let mut record = Record::new(instance);
    record.required_java = version.required_java;
    record.launch_version = Some(version.launch_version.clone());
    write(&directory.path().join(CONFIG_FILE), &record)?;

    let publish = || {
        ensure!(!destination.try_exists()?, "目标实例目录已存在");
        fs::rename(directory.path(), destination).context(tr!("保存实例目录"))
    };

    if let Some(shared) = &instance.shared_directory {
        let game = shared.join("game");
        #[cfg(not(target_os = "android"))]
        fs::create_dir_all(&game).context(tr!("创建共用游戏目录"))?;
        #[cfg(target_os = "android")]
        let created = {
            fs::create_dir_all(shared)?;

            match fs::create_dir(&game) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && game.is_dir() => {
                    false
                }
                Err(error) => return Err(error).context(tr!("创建共用游戏目录")),
            }
        };

        if let Some(pack) = contents {
            #[cfg(target_os = "android")]
            if created {
                minecraft::launch::seed_android_options(pack.game)?;
            }

            shared_game::install_pack(
                shared,
                pack.game,
                pack.mods,
                pack.shared_hashes,
                destination,
                publish,
            )?;
            return Ok(destination.to_owned());
        }

        #[cfg(target_os = "android")]
        if created {
            minecraft::launch::seed_android_options(&game)?;
        }
    } else {
        let game = directory.path().join("game");
        if let Some(pack) = contents {
            fs::rename(pack.game, &game).context(tr!("提交整合包的游戏目录"))?;
            mods::write_manifest(directory.path(), pack.mods)?;
        } else {
            fs::create_dir(&game)?;
        }

        #[cfg(target_os = "android")]
        minecraft::launch::seed_android_options(&game)?;
    }

    publish()?;

    Ok(destination.to_owned())
}

/// State required to validate a queued edit, without retaining the instance's
/// installed content or reading the active selection on the worker thread.
#[derive(PartialEq, Eq)]
pub struct SettingsTarget {
    directory: PathBuf,
    version: String,
    loader: Loader,
    build: Option<String>,
    launch_version: String,
    shared: bool,
}

impl SettingsTarget {
    pub fn new(instance: &Instance) -> Result<Self> {
        let directory = instance
            .directory
            .clone()
            .context(tr!("实例还未安装完成"))?;
        let launch = instance
            .launch_version
            .as_ref()
            .unwrap_or(&instance.version);

        Ok(Self {
            directory,
            version: instance.version.clone(),
            loader: instance.loader,
            build: instance.build.clone(),
            launch_version: launch.clone(),
            shared: instance.shared_directory.is_some(),
        })
    }

    fn update(&self, edit: impl FnOnce(&mut serde_json::Value) -> Result<()>) -> Result<()> {
        let _lock = minecraft::game_directory::lock(&self.directory)?;
        let file = self.directory.join(CONFIG_FILE);
        let mut config = load_matching_config(&file, self)?;

        edit(&mut config)?;
        write(&file, &config)
    }

    /// A separate settings draft may still own unconfirmed options and an icon.
    pub fn rename(&self, name: &str) -> Result<()> {
        self.update(|config| {
            config["name"] = name.into();
            Ok(())
        })
    }

    pub fn save(&self, name: &str, options: &InstanceOptions, icon: &InstanceIcon) -> Result<()> {
        self.update(|config| {
            config["name"] = name.into();
            config["options"] = serde_json::to_value(options)?;
            config["icon"] = serde_json::to_value(SavedIcon::from(icon))?;
            Ok(())
        })
    }
}

pub fn save_instance_name(instance: &Instance, name: &str) -> Result<()> {
    SettingsTarget::new(instance)?.rename(name)
}

pub fn save_settings(
    instance: &Instance,
    name: &str,
    options: &InstanceOptions,
    icon: &InstanceIcon,
) -> Result<()> {
    SettingsTarget::new(instance)?.save(name, options, icon)
}

pub fn save_loader_change(
    instance: &Instance,
    loader: Option<&LoaderSelection>,
    installed: &InstalledVersion,
) -> Result<()> {
    let directory = instance
        .directory
        .as_deref()
        .context(tr!("实例还未安装完成"))?;
    let content = instance
        .content_directory()
        .context(tr!("实例还未安装完成"))?;
    let _instance_lock = minecraft::game_directory::lock(directory)?;
    let _content_lock = (content != directory)
        .then(|| minecraft::game_directory::lock(content))
        .transpose()?;
    let _active_game = minecraft::game_directory::lock_if_present(content)?;

    #[cfg(not(target_os = "android"))]
    minecraft::game_directory::check_game_processes(content)?;
    let file = directory.join(CONFIG_FILE);
    let mut config = load_matching_config(&file, &SettingsTarget::new(instance)?)?;
    let original = config.clone();

    config["loader"] =
        serde_json::to_value(loader.map_or(Loader::Vanilla, |loader| loader.loader))?;
    config["build"] = serde_json::to_value(loader.map(|loader| loader.build.as_str()))?;
    config["launch_version"] = serde_json::to_value(&installed.launch_version)?;
    config["required_java"] = serde_json::to_value(installed.required_java)?;
    let point = restore::capture(
        directory,
        restore::Operation::Loader,
        [],
        None,
        Some((&original, &config)),
    )?;
    write(&file, &config)?;
    point.complete();

    Ok(())
}

fn load_matching_config(file: &Path, instance: &SettingsTarget) -> Result<serde_json::Value> {
    let config: serde_json::Value = serde_json::from_reader(BufReader::new(File::open(file)?))?;
    let saved = Record::deserialize(&config)?;
    ensure!(
        config.is_object()
            && saved.version == instance.version
            && saved.loader == instance.loader
            && saved.build == instance.build
            && saved.launch_version.as_deref().unwrap_or(&saved.version) == instance.launch_version
            && (saved.game_location == GameLocation::Shared) == instance.shared,
        tr!("实例运行配置已更改，请重新打开启动器。")
    );
    Ok(config)
}

/// Capture only the two paths covered by the removal confirmation.
#[derive(PartialEq, Eq)]
pub struct RemovalTarget {
    directory: PathBuf,
    content: PathBuf,
}

impl RemovalTarget {
    pub fn new(instance: &Instance) -> Result<Self> {
        Ok(Self {
            directory: instance
                .directory
                .clone()
                .context(tr!("实例还未安装完成"))?,
            content: instance
                .content_directory()
                .context(tr!("实例还未安装完成"))?
                .to_owned(),
        })
    }

    pub fn content(&self) -> &Path {
        &self.content
    }

    pub fn matches(&self, instance: &Instance) -> bool {
        instance.directory.as_deref() == Some(self.directory.as_path())
            && instance.content_directory() == Some(self.content())
    }

    pub fn remove(&self) -> Result<()> {
        let directory = self.directory.as_path();
        let content = self.content();
        let _instance_lock = minecraft::game_directory::lock(directory)?;
        let _content_lock = (content != directory)
            .then(|| minecraft::game_directory::lock(content))
            .transpose()?;
        let _active_game = minecraft::game_directory::lock_if_present(content)?;

        #[cfg(not(target_os = "android"))]
        minecraft::game_directory::check_game_processes(content)?;
        #[cfg(windows)]
        drop(_active_game);

        match fs::remove_dir_all(directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result.with_context(|| tr_format!("删除 {}", directory.display())),
        }
    }
}

pub fn write(path: &Path, record: &impl Serialize) -> Result<()> {
    let mut staged = NamedTempFile::new_in(path.parent().context(tr!("保存目录无效"))?)?;
    {
        let output = &mut staged;
        #[cfg(test)]
        let output = faults::writer(path, output);
        let mut buffer = BufWriter::new(output);
        serde_json::to_writer(&mut buffer, record)?;
        buffer.flush()?;
    }

    staged.as_file().sync_all()?;
    staged.persist(path)?;

    Ok(())
}

// Private, short-lived metadata locks. Unlike the game directory lock these
// must never be retained by a concurrently spawned child until exec.
pub struct MetadataLock(File);
impl Drop for MetadataLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub fn lock(path: &Path) -> Result<MetadataLock> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .context(tr!("打开数据文件锁"))?;
    file.try_lock().context(tr!("另一个进程正在修改相关数据"))?;
    Ok(MetadataLock(file))
}

fn real_directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            anyhow::ensure!(
                metadata.is_dir(),
                tr_format!("{} 不是实例内的普通目录", path.display())
            );
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| tr_format!("检查 {}", path.display())),
    }
}

fn move_noclobber(source: &Path, target: &Path) -> io::Result<()> {
    let mut file = tempfile::TempPath::try_from_path(source)?;
    file.disable_cleanup(true);
    file.persist_noclobber(target)?;
    Ok(())
}

// Detach the journal before deleting files so a partial cleanup cannot trigger another undo.
fn finish_transaction(directory: &Path, pending: &Path) -> io::Result<()> {
    match tempfile::tempdir_in(directory) {
        Ok(cleanup) => fs::rename(pending, cleanup.path().join("done")),
        Err(error) if error.kind() == io::ErrorKind::StorageFull => {
            // A full volume may still allow a same-directory rename without a new inode.
            // Leave the journal in place if the filesystem cannot move it exclusively.
            let cleanup = tempfile::Builder::new()
                .disable_cleanup(true)
                .make_in(directory, |path| move_noclobber(pending, path))?;
            fs::remove_dir_all(cleanup.path())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/store.rs"]
mod tests;

#[cfg(target_os = "android")]
pub fn apply_mobile_options(
    instance: &Instance,
    options: &InstanceOptions,
    distance: u8,
) -> Result<()> {
    let directory = instance
        .directory
        .as_deref()
        .context(tr!("实例还未安装完成"))?;
    anyhow::ensure!(instance.shared_directory.is_none(), "Shared game directory");
    let _lock = minecraft::game_directory::lock(directory)?;
    let _active = minecraft::game_directory::lock_if_present(directory)?;
    let file = directory.join(CONFIG_FILE);
    let original = load_matching_config(&file, &SettingsTarget::new(instance)?)?;
    let mut updated = original.clone();

    updated["options"] = serde_json::to_value(options)?;
    write(&file, &updated)?;

    if let Err(error) =
        minecraft::launch::android_advice::apply_distance(&directory.join("game"), distance)
    {
        write(&file, &original)?;
        return Err(error);
    }

    Ok(())
}
