mod files;
#[cfg(not(target_os = "android"))]
pub mod incoming;
mod local_pack;

pub(super) use files::stage_local_mods;
pub use files::{LocalMods, copy_managed_game};
pub use local_pack::{LocalPack, PackFormat, PackPreview};
pub(super) use local_pack::{local_pack_target, stage_local_pack};

use files::copy_game;
pub(super) use files::{LOCAL_CONTENT, SAVES};

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use tempfile::TempDir;

use super::{
    Control, InstalledVersion, Loader, LoaderSelection, Stage, Version, install,
    manifest::safe_name, version_catalog, world::WorldSource,
};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct Profile {
    pub game: String,
    pub loader: Option<LoaderSelection>,
    pub name: String,
    source: WorldSource,
    directory: PathBuf,
}

impl Profile {
    pub fn source(&self) -> &WorldSource {
        &self.source
    }
}

#[derive(Default, serde::Serialize)]
pub struct Discovery {
    pub profiles: Vec<Profile>,
    pub unsupported: Vec<String>,
}

#[derive(Deserialize)]
struct Pack {
    components: Vec<Component>,
}

#[derive(Deserialize)]
struct Component {
    uid: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VersionProfile {
    id: String,
    inherits_from: Option<String>,
    #[serde(default)]
    libraries: Vec<Library>,
}

#[derive(Deserialize)]
struct Library {
    name: String,
}

#[derive(Deserialize)]
struct XmclInstance {
    name: Option<String>,
    edition: Option<String>,
    runtime: BTreeMap<String, String>,
}

fn xmcl_profile(source: &WorldSource, root: &Path) -> Result<Profile> {
    let mut instance: XmclInstance = read_json(&root.join("instance.json"))?;
    ensure!(
        instance
            .edition
            .as_deref()
            .is_none_or(|edition| edition == "java"),
        tr!("只支持 Minecraft Java 版实例")
    );
    let game = instance
        .runtime
        .remove("minecraft")
        .context(tr!("实例缺少 Minecraft 版本"))?;
    safe_name(&game)?;
    let mut loader = None;
    for (name, build) in instance
        .runtime
        .into_iter()
        .filter(|(_, build)| !build.is_empty())
    {
        let kind = match name.as_str() {
            "fabricLoader" => Loader::Fabric,
            "forge" => Loader::Forge,
            "neoForged" => Loader::NeoForge,
            "quiltLoader" => Loader::Quilt,
            _ => bail!("{} - {name}", tr!("不支持的实例组件")),
        };
        ensure!(loader.is_none(), tr!("实例包含多个 Mod 加载器"));
        loader = Some(loader_selection(kind, &game, &build)?);
    }

    let name = instance
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| game.clone());

    Ok(Profile {
        game,
        loader,
        name,
        source: source.clone(),
        directory: root.to_owned(),
    })
}

fn loader_selection(loader: Loader, game: &str, version: &str) -> Result<LoaderSelection> {
    let version = if loader == Loader::Forge || (loader == Loader::NeoForge && game == "1.20.1") {
        version.strip_prefix(&format!("{game}-")).unwrap_or(version)
    } else {
        version
    };

    safe_name(version)?;

    Ok(LoaderSelection {
        loader,
        build: version.to_owned(),
        java: None,
    })
}

fn prism_profile(source: &WorldSource, root: &Path) -> Result<Profile> {
    let pack: Pack = read_json(&root.join("mmc-pack.json"))?;
    let game = pack
        .components
        .iter()
        .find(|item| item.uid == "net.minecraft")
        .context(tr!("实例缺少 Minecraft 版本"))?
        .version
        .clone();
    safe_name(&game)?;
    let mut loader = None;
    for component in pack.components {
        let kind = match component.uid.as_str() {
            "net.fabricmc.fabric-loader" => Loader::Fabric,
            "net.minecraftforge" => Loader::Forge,
            "net.neoforged" => Loader::NeoForge,
            "org.quiltmc.quilt-loader" => Loader::Quilt,
            "net.minecraft"
            | "org.lwjgl"
            | "org.lwjgl3"
            | "net.fabricmc.intermediary"
            | "org.quiltmc.hashed"
            | "org.quiltmc.intermediary" => continue,
            other => bail!("{}: {other}", tr!("不支持的实例组件")),
        };
        ensure!(loader.is_none(), tr!("实例包含多个 Mod 加载器"));
        loader = Some(loader_selection(kind, &game, &component.version)?);
    }

    let directory = [root.join(".minecraft"), root.join("minecraft")]
        .into_iter()
        .find(|path| path.is_dir())
        .context(tr!("找不到实例游戏目录"))?;
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&game)
        .to_owned();

    Ok(Profile {
        game,
        loader,
        name,
        source: source.clone(),
        directory,
    })
}

fn version_profile(source: &WorldSource, metadata: &Path, shared: &Path) -> Result<Profile> {
    let profile: VersionProfile = read_json(metadata)?;
    let name = profile.id;
    let game = profile.inherits_from.as_deref().unwrap_or(&name);

    safe_name(game)?;
    let mut loader = None;
    for library in profile.libraries {
        let mut fields = library.name.split(':');
        let kind = match (fields.next(), fields.next()) {
            (Some("net.fabricmc"), Some("fabric-loader")) => Loader::Fabric,
            (Some("net.minecraftforge"), Some("forge")) => Loader::Forge,
            (Some("net.neoforged"), Some("forge" | "neoforge")) => Loader::NeoForge,
            (Some("org.quiltmc"), Some("quilt-loader")) => Loader::Quilt,
            (Some("optifine" | "com.mumfrey"), _) => bail!("{}", tr!("不支持的实例组件")),
            _ => continue,
        };
        let build = fields.next().context(tr!("实例缺少加载器版本"))?;
        let detected = loader_selection(kind, game, build)?;

        ensure!(
            loader.as_ref().is_none_or(|existing| existing == &detected),
            tr!("实例包含多个 Mod 加载器")
        );
        loader = Some(detected);
    }

    ensure!(
        loader.is_some() || game == name,
        tr!("无法识别此版本的 Mod 加载器")
    );
    let isolated = metadata.parent().context(tr!("找不到实例游戏目录"))?;
    let directory = if SAVES
        .iter()
        .chain(LOCAL_CONTENT)
        .any(|entry| isolated.join(entry).exists())
    {
        isolated
    } else {
        shared
    };

    Ok(Profile {
        game: game.to_owned(),
        loader,
        name,
        source: source.clone(),
        directory: directory.to_owned(),
    })
}

/// Reads launcher metadata to select a runtime. Imported launch arguments, runtime
/// files and library URLs are never used to run the game.
pub fn discover(source: &WorldSource) -> Result<Discovery> {
    let source_path = source.path();
    let root = source_path
        .canonicalize()
        .context(tr!("无法打开实例目录"))?;
    ensure!(root.is_dir(), tr!("请选择实例文件夹"));

    let prism = if root.join("mmc-pack.json").is_file() {
        Some(root.as_path())
    } else {
        root.parent().filter(|parent| {
            matches!(
                root.file_name().and_then(|name| name.to_str()),
                Some(".minecraft" | "minecraft")
            ) && parent.join("mmc-pack.json").is_file()
        })
    };

    if let Some(prism) = prism {
        return Ok(Discovery {
            profiles: vec![prism_profile(source, prism)?],
            unsupported: Vec::new(),
        });
    }

    if root.join("instance.json").is_file() && !root.join("versions").is_dir() {
        return Ok(Discovery {
            profiles: vec![xmcl_profile(source, &root)?],
            unsupported: Vec::new(),
        });
    }

    let direct = root
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| root.join(format!("{name}.json")));

    if let Some(metadata) = direct.filter(|path| path.is_file()) {
        let shared = root
            .parent()
            .filter(|parent| parent.ends_with("versions"))
            .and_then(Path::parent)
            .unwrap_or(&root);
        return Ok(Discovery {
            profiles: vec![version_profile(source, &metadata, shared)?],
            unsupported: Vec::new(),
        });
    }

    let game = if root.join("versions").is_dir() {
        root
    } else {
        root.join(".minecraft")
    };

    let entries = fs::read_dir(game.join("versions")).context(tr!("找不到 Minecraft 版本目录"))?;
    let mut found = Discovery::default();

    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };

        let metadata = entry.path().join(format!("{name}.json"));

        if metadata.is_file() {
            match version_profile(source, &metadata, &game) {
                Ok(profile) => found.profiles.push(profile),
                Err(error) => found.unsupported.push(format!("{name} - {error:#}")),
            }
        }
    }

    found.profiles.sort_by(|a, b| a.name.cmp(&b.name));
    found.unsupported.sort();

    if found.profiles.is_empty() {
        bail!(
            "{}{}",
            tr!("未找到可导入的 Minecraft 版本"),
            found
                .unsupported
                .first()
                .map_or_else(String::new, |reason| format!(" - {reason}"))
        );
    }

    Ok(found)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "{} - {}",
        tr!("实例记录不是普通文件"),
        path.display()
    );
    let file = File::open(path)?;
    ensure!(
        file.metadata()?.len() <= 8 * 1024 * 1024,
        tr!("实例配置文件过大")
    );
    serde_json::from_reader(BufReader::new(file)).with_context(|| path.display().to_string())
}

pub struct StagedMigration {
    pub directory: TempDir,
    pub version: Version,
    pub runtime: InstalledVersion,
}

pub(super) fn stage(profile: &Profile, root: &Path, control: &Control) -> Result<StagedMigration> {
    control.stage(Stage::Metadata, Some(profile.game.clone()));
    let version = version_catalog(control)?
        .into_iter()
        .find(|version| version.id == profile.game)
        .context(tr!("Mojang 官方版本目录中没有此游戏版本"))?;
    let runtime = install(
        &version,
        profile.loader.as_ref(),
        &root.join("minecraft"),
        None,
        #[cfg(not(target_os = "android"))]
        &super::settings::JavaChoice::Auto,
        control,
    )?;
    let instances = root.join("instances");

    fs::create_dir_all(&instances)?;
    let directory = tempfile::tempdir_in(&instances)?;
    let game = directory.path().join("game");
    fs::create_dir(&game)?;

    // Keep the SAF cache lease alive for the entire copy, including retries.
    let _source = &profile.source;
    copy_game(&profile.directory, &game, true, true, |path| {
        control.stage(Stage::PackOverrides, Some(path.display().to_string()));
        control.checkpoint()
    })?;
    control.stage(Stage::Save, None);

    Ok(StagedMigration {
        directory,
        version,
        runtime,
    })
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/migration.rs"]
mod tests;
