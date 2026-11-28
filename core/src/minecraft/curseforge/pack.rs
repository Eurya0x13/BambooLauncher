use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use zip::ZipArchive;

use super::{Client, Release};
use crate::minecraft::{
    Control, Loader, LoaderSelection, Stage,
    files::{self, FileSpec},
    manifest::safe_name,
    migration::{PackPreview, local_pack_target},
    modrinth::{ModRecord, valid_filename},
    pack::{Overrides, PackRecord, PackTarget, StagedPack, stage_game, staging_dir},
};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct PackRequest {
    pub isolation: crate::minecraft::settings::Isolation,
    #[cfg(not(target_os = "android"))]
    pub java: crate::minecraft::settings::JavaChoice,
    pub client: Client,
    pub project: u32,
    pub title: String,
    pub release: Arc<Release>,
    pub game: Option<String>,
    pub loader: Option<Loader>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    manifest_type: String,
    manifest_version: u32,
    minecraft: Minecraft,
    overrides: String,
    files: Vec<RequiredFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Minecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<LoaderEntry>,
}

#[derive(Deserialize)]
struct LoaderEntry {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Deserialize)]
struct RequiredFile {
    #[serde(rename = "projectID")]
    project: u32,
    #[serde(rename = "fileID")]
    file: u32,
    required: bool,
}

impl Manifest {
    fn read(archive: &mut ZipArchive<File>) -> Result<Self> {
        let file = archive
            .by_name("manifest.json")
            .context("整合包缺少 manifest.json")?;
        ensure!(
            file.is_file() && file.size() <= files::METADATA_LIMIT,
            "CurseForge 清单无效或过大"
        );
        let mut data = Vec::new();
        file.take(files::METADATA_LIMIT + 1)
            .read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 <= files::METADATA_LIMIT,
            "CurseForge 清单过大"
        );
        let manifest: Self = serde_json::from_slice(&data).context("解析 CurseForge 清单")?;
        ensure!(
            manifest.manifest_type == "minecraftModpack" && manifest.manifest_version == 1,
            "该 ZIP 不是受支持的 CurseForge Java 整合包"
        );
        if !manifest.overrides.is_empty() {
            files::archive_path(&manifest.overrides)?;
        }
        Ok(manifest)
    }

    fn runtime(&self) -> Result<(&str, Option<LoaderSelection>)> {
        let game = safe_name(&self.minecraft.version)?;
        let mut primary = self
            .minecraft
            .mod_loaders
            .iter()
            .filter(|loader| loader.primary);
        let selection = primary
            .next()
            .or_else(|| self.minecraft.mod_loaders.first());
        ensure!(primary.next().is_none(), "整合包指定了多个主要加载器");
        let Some(entry) = selection else {
            return Ok((game, None));
        };
        let (label, build) = entry.id.split_once('-').context("整合包的加载器版本无效")?;
        let loader = match label {
            "fabric" => Loader::Fabric,
            "forge" => Loader::Forge,
            "neoforge" => Loader::NeoForge,
            "quilt" => Loader::Quilt,
            _ => anyhow::bail!("暂不支持 CurseForge 加载器 {label}"),
        };
        let build = if loader == Loader::Forge || (loader == Loader::NeoForge && game == "1.20.1") {
            build.strip_prefix(&format!("{game}-")).unwrap_or(build)
        } else {
            build
        };
        Ok((
            game,
            Some(LoaderSelection {
                loader,
                build: safe_name(build)?.to_owned(),
                java: None,
            }),
        ))
    }

    fn client_files(
        &self,
        client: &Client,
        control: &Control,
    ) -> Result<(Vec<FileSpec>, HashMap<PathBuf, ModRecord>)> {
        let required: Vec<_> = self.files.iter().filter(|file| file.required).collect();
        let mut projects: Vec<_> = required.iter().map(|file| file.project).collect();
        projects.sort_unstable();
        projects.dedup();
        let mut project_info = HashMap::new();
        for ids in projects.chunks(50) {
            control.checkpoint()?;
            project_info.extend(
                client
                    .required_projects(ids)?
                    .into_iter()
                    .map(|project| (project.id, project)),
            );
        }
        let mut downloads = Vec::new();
        let mut mods = HashMap::new();
        let mut paths = HashSet::new();
        for batch in required.chunks(50) {
            control.checkpoint()?;
            let ids: Vec<_> = batch.iter().map(|file| file.file).collect();
            let files: HashMap<_, _> = client
                .required_files(&ids)?
                .into_iter()
                .map(|file| (file.id, file))
                .collect();
            for required in batch {
                let project = project_info
                    .get(&required.project)
                    .with_context(|| format!("缺少必需项目 {}", required.project))?;
                ensure!(
                    project.allow_mod_distribution != Some(false),
                    "「{}」未开放第三方分发",
                    project.name
                );
                ensure!(
                    project.is_available != Some(false),
                    "必需项目「{}」已不可用",
                    project.name
                );
                let file = files
                    .get(&required.file)
                    .filter(|file| file.mod_id == required.project)
                    .with_context(|| {
                        format!("缺少「{}」的必需文件 {}", project.name, required.file)
                    })?;
                let folder = match project.class_id {
                    Some(6)
                        if valid_filename(&file.filename)
                            && files::valid_path_component(&file.filename) =>
                    {
                        "mods"
                    }
                    Some(12) if file.is_zip() => "resourcepacks",
                    Some(6552) if file.is_zip() => "shaderpacks",
                    _ => anyhow::bail!("暂不支持整合包中的必需文件「{}」", file.filename),
                };
                let path = Path::new(folder).join(&file.filename);
                ensure!(
                    paths.insert(path.to_string_lossy().to_lowercase()),
                    "整合包含有重名文件 {}",
                    path.display()
                );
                downloads.push(client.file_spec(file, path.clone())?);
                if folder == "mods" {
                    mods.insert(
                        path,
                        ModRecord {
                            project_id: format!("{}:{}", client.namespace(), project.id),
                            version_id: format!("{}:{}", client.namespace(), file.id),
                            name: project.name.clone(),
                            version: file.name.clone(),
                            filename: file.filename.clone(),
                        },
                    );
                }
            }
        }
        Ok((downloads, mods))
    }
}

pub(in crate::minecraft) fn inspect_local(archive: &mut ZipArchive<File>) -> Result<PackPreview> {
    let manifest = Manifest::read(archive)?;
    let (game, loader) = manifest.runtime()?;
    Ok(PackPreview {
        game: game.to_owned(),
        loader,
        required_files: manifest.files.iter().filter(|file| file.required).count(),
        name: manifest.name,
        version: manifest.version,
    })
}

pub(in crate::minecraft) fn stage_local(
    mut archive: ZipArchive<File>,
    preview: PackPreview,
    title: String,
    root: &Path,
    control: &Control,
) -> Result<StagedPack> {
    let manifest = Manifest::read(&mut archive)?;
    let client = if preview.required_files > 0 {
        Some(Client::from_env()?.context(tr!("此整合包的必需文件需要配置 CurseForge API Key"))?)
    } else {
        None
    };
    let target = local_pack_target(preview, title);
    stage_archive(
        archive,
        manifest,
        client.as_ref(),
        staging_dir(root)?,
        root,
        target,
        control,
    )
}

pub(in crate::minecraft) fn stage_pack(
    request: PackRequest,
    root: &Path,
    control: &Control,
) -> Result<StagedPack> {
    let release = &request.release;
    control.stage(Stage::PackArchive, Some(release.filename.clone()));
    ensure!(
        release.mod_id == request.project && release.is_client_pack(),
        "所选 ZIP 与整合包不匹配"
    );
    let directory = staging_dir(root)?;
    let spec = request.client.file_spec(release, "pack.zip".into())?;
    control.totals(1, spec.size.unwrap_or_default());
    spec.fetch(&request.client.agent, directory.path(), control, Some(0))?;

    control.stage(Stage::Metadata, Some("manifest.json".into()));
    let mut archive = ZipArchive::new(File::open(directory.path().join("pack.zip"))?)
        .context("打开 CurseForge 整合包 ZIP")?;
    let manifest = Manifest::read(&mut archive)?;
    let (game, loader) = manifest.runtime()?;
    ensure!(
        request
            .game
            .as_deref()
            .is_none_or(|selected| selected == game),
        "ZIP 清单中的 Minecraft 版本与选择不符"
    );
    ensure!(
        request.loader.is_none_or(|selected| loader
            .as_ref()
            .is_some_and(|loader| loader.loader == selected)),
        "ZIP 清单中的加载器与选择不符"
    );

    let location = request.isolation.location(
        loader
            .as_ref()
            .map_or(crate::minecraft::Loader::Vanilla, |loader| loader.loader),
    );
    let origin = request.client.namespace();
    let target = PackTarget {
        record: PackRecord {
            project_id: format!("{origin}:{}", request.project),
            version_id: format!("{origin}:{}", release.id),
            title: request.title,
            version: release.name.clone(),
        },
        icon_url: None,
        location,
        #[cfg(not(target_os = "android"))]
        java: request.java,
    };
    stage_archive(
        archive,
        manifest,
        Some(&request.client),
        directory,
        root,
        target,
        control,
    )
}

fn stage_archive(
    mut archive: ZipArchive<File>,
    manifest: Manifest,
    client: Option<&Client>,
    directory: tempfile::TempDir,
    root: &Path,
    target: PackTarget,
    control: &Control,
) -> Result<StagedPack> {
    let (game, loader) = manifest.runtime()?;
    ensure!(
        client.is_some() || !manifest.files.iter().any(|file| file.required),
        tr!("此整合包的必需文件需要配置 CurseForge API Key")
    );
    let (files, mut known_mods) = client.map_or_else(
        || Ok((Vec::new(), HashMap::new())),
        |client| manifest.client_files(client, control),
    )?;
    let overrides = Overrides::read(&mut archive, &manifest.overrides, None)?;
    let default_agent = files::agent();
    let agent = client.map_or(&default_agent, |client| &client.agent);
    let (game, runtime, game_dir) = stage_game(
        root,
        directory.path(),
        game,
        loader.as_ref(),
        &files,
        #[cfg(not(target_os = "android"))]
        &target.java,
        agent,
        control,
    )?;
    let mut installed_hashes = files
        .iter()
        .filter(|file| known_mods.contains_key(&file.path))
        .map(|file| (file.path.clone(), file.sha1.clone()))
        .collect();
    control.stage(Stage::PackOverrides, None);
    overrides.apply(&mut archive, &game_dir, &mut installed_hashes, control)?;
    known_mods.retain(|path, _| installed_hashes.contains_key(path));
    let mods = installed_mods(&game_dir, known_mods)?;
    control.checkpoint()?;
    control.stage(Stage::Save, None);
    Ok(StagedPack {
        directory,
        pack: target.record,
        icon: None,
        game,
        loader,
        runtime,
        location: target.location,
        mods,
    })
}

fn installed_mods(game: &Path, mut known: HashMap<PathBuf, ModRecord>) -> Result<Vec<ModRecord>> {
    let path = game.join("mods");
    let files = match fs::read_dir(&path) {
        Ok(files) => files,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("读取整合包模组"),
    };
    let mut mods = Vec::new();
    for file in files {
        let file = file?;
        let filename = file.file_name().into_string().unwrap_or_default();
        if !file.file_type()?.is_file() || !valid_filename(&filename) {
            continue;
        }
        let relative = Path::new("mods").join(&filename);
        mods.push(known.remove(&relative).unwrap_or_else(|| ModRecord {
            project_id: format!("local:{filename}"),
            version_id: String::new(),
            name: filename[..filename.len() - 4].to_owned(),
            version: "整合包随附".into(),
            filename,
        }));
    }
    mods.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(mods)
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/curseforge/pack.rs"]
mod tests;
