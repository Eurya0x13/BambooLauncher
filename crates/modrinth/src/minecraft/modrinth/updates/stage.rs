use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use tempfile::TempDir;

use super::super::{Dependency, InstalledMod, ModRecord, Version};
use super::{ModFingerprint, ModVersionCheck, fingerprint, installed_file, newer};
use crate::minecraft::{Control, Loader, Stage, download::batch as fetch_batch, files::FileSpec};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ModUpdateInput {
    pub installed: InstalledMod,
    pub checked: Option<ModVersionCheck>,
    pub selected: bool,
}

impl ModUpdateInput {
    fn version(&self, after: bool) -> Option<&Version> {
        let checked = self.checked.as_ref()?;
        if after && self.selected {
            checked.available.as_deref()
        } else {
            Some(&checked.current)
        }
    }

    fn matches_dependency(&self, dependency: &Dependency, after: bool) -> bool {
        let record = &self.installed.record;
        let version = self.version(after);

        if dependency.project_id.is_some() || dependency.version_id.is_some() {
            let project = version.map_or(&record.project_id, |version| &version.project_id);
            let id = version.map_or(&record.version_id, |version| &version.id);

            dependency
                .project_id
                .as_ref()
                .is_none_or(|value| value == project)
                && dependency
                    .version_id
                    .as_ref()
                    .is_none_or(|value| value == id)
        } else {
            let filename = if after && self.selected {
                version
                    .and_then(Version::main_file)
                    .map_or(&record.filename, |file| &file.filename)
            } else {
                &record.filename
            };

            dependency.file_name.as_ref() == Some(filename)
        }
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ModUpdateRequest {
    pub directory: PathBuf,
    pub game: String,
    pub loader: Loader,
    pub inputs: Vec<ModUpdateInput>,
}

impl ModUpdateRequest {
    /// The queue ticket may survive a successful publication of mods.json.
    pub fn committed(&self, manifest: &[ModRecord]) -> Result<bool> {
        let mut targets = Vec::new();

        for input in self.inputs.iter().filter(|item| item.selected) {
            let version = input.version(true).context(tr!("缺少目标版本"))?;
            let file = version
                .main_file()
                .context(tr!("没有可安装的主 JAR 文件"))?;

            if !manifest.iter().any(|record| {
                record.project_id == version.project_id
                    && record.version_id == version.id
                    && record.filename == file.filename
            }) {
                return Ok(false);
            }

            targets.push(file);
        }

        let mods = self.directory.join("game/mods");
        for file in &targets {
            let path = installed_file(&mods, &file.filename)?;
            verify_replacement(&path, &file.hashes.sha1)?;
        }

        Ok(!targets.is_empty())
    }
}

pub struct PreparedModUpdate {
    pub before: InstalledMod,
    pub after: ModRecord,
    pub original: ModFingerprint,
    pub sha1: String,
}

pub struct StagedModUpdates {
    pub directory: TempDir,
    pub updates: Vec<PreparedModUpdate>,
    pub installed: Vec<InstalledMod>,
}

pub fn verify_replacement(path: &Path, sha1: &str) -> Result<()> {
    let file = fingerprint(path, None, &Control::default())?;
    ensure!(
        file.sha1.eq_ignore_ascii_case(sha1),
        tr!("文件与更新记录不一致")
    );
    Ok(())
}

fn check_dependencies(inputs: &[ModUpdateInput]) -> Result<()> {
    for input in inputs.iter().filter(|input| input.installed.enabled) {
        let Some(version) = input.version(true) else {
            continue;
        };

        let name = &input.installed.record.name;

        for dependency in &version.dependencies {
            if !matches!(
                dependency.dependency_type.as_str(),
                "required" | "incompatible"
            ) {
                continue;
            }

            let find = |after| {
                inputs.iter().find(|other| {
                    other.installed.enabled && other.matches_dependency(dependency, after)
                })
            };
            let after = find(true);

            if dependency.dependency_type == "required"
                && after.is_none()
                && (input.selected || find(false).is_some())
            {
                let required = inputs
                    .iter()
                    .find(|item| {
                        item.matches_dependency(dependency, true)
                            || item.matches_dependency(dependency, false)
                    })
                    .map(|item| item.installed.record.name.as_str())
                    .or(dependency.project_id.as_deref())
                    .or(dependency.file_name.as_deref())
                    .or(dependency.version_id.as_deref())
                    .unwrap_or(tr!("必需依赖"));
                anyhow::bail!(tr_format!(
                    "「{name}」需要兼容且已启用的「{required}」，请先处理模组依赖",
                    name = name,
                    required = required
                ));
            }

            if dependency.dependency_type == "incompatible"
                && let Some(conflict) = after
                && (input.selected || find(false).is_none())
            {
                anyhow::bail!(tr_format!(
                    "「{name}」与更新后启用的「{}」冲突",
                    conflict.installed.record.name,
                    name = name
                ));
            }
        }
    }

    Ok(())
}

pub fn stage_mod_updates(request: ModUpdateRequest, control: &Control) -> Result<StagedModUpdates> {
    control.stage(Stage::Metadata, None);
    let mut files = Vec::new();
    let mut plans = Vec::new();
    let mut projects = HashSet::new();
    let mut filenames = HashSet::new();

    for input in request.inputs.iter().filter(|input| input.selected) {
        control.checkpoint()?;
        let before = &input.installed.record;
        let checked = input.checked.as_ref().context(tr!("缺少模组检查结果"))?;
        let version = checked.available.as_deref().context(tr!("缺少目标版本"))?;

        ensure!(
            newer(
                &checked.current,
                version,
                &checked.sha1,
                &request.game,
                request.loader
            ),
            tr_format!("「{}」的目标版本已不适用，请重新检查", before.name)
        );
        let file = version
            .main_file()
            .context(tr!("没有可安装的主 JAR 文件"))?;
        ensure!(
            projects.insert(version.project_id.as_str()),
            tr!("批次包含同一模组的多个副本")
        );
        ensure!(
            filenames.insert(file.filename.to_lowercase()),
            tr_format!("多个模组提供同名文件 {}", file.filename)
        );
        let replacement = ModRecord {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            name: before.name.clone(),
            version: version.version_number.clone(),
            filename: file.filename.clone(),
        };
        files.push(FileSpec::new(
            PathBuf::from(&file.filename),
            file.filename.clone(),
            file.url.clone(),
            file.hashes.sha1.clone(),
            Some(file.size),
        ));
        plans.push((
            &input.installed,
            &checked.sha1,
            replacement,
            file.hashes.sha1.clone(),
        ));
    }

    ensure!(!files.is_empty(), tr!("请选择有更新的模组"));
    check_dependencies(&request.inputs)?;
    let directory = tempfile::Builder::new()
        .prefix(".mod-update-download-")
        .tempdir_in(&request.directory)
        .context(tr!("创建模组更新目录"))?;
    control.totals(files.len(), files.iter().filter_map(|file| file.size).sum());
    control.stage(Stage::ModFiles, None);
    fetch_batch(directory.path(), control, &files)?;

    let mods = request.directory.join("game/mods");
    let mut updates = Vec::new();

    for (before, hash, after, sha1) in plans {
        control.checkpoint()?;
        let path = installed_file(&mods, &before.record.filename)
            .with_context(|| tr_format!("核对「{}」的原文件", before.record.name))?;
        ensure!(
            (path.file_name().and_then(|name| name.to_str())
                == Some(before.record.filename.as_str()))
                == before.enabled,
            tr_format!("「{}」的启停状态已更改，请重新检查", before.record.name)
        );
        let original = fingerprint(&path, None, control)
            .with_context(|| tr_format!("核对「{}」的原文件", before.record.name))?;
        ensure!(
            original.sha1.eq_ignore_ascii_case(hash),
            tr_format!("「{}」的文件已更改，请重新检查", before.record.name)
        );
        updates.push(PreparedModUpdate {
            before: before.clone(),
            after,
            original,
            sha1,
        });
    }

    control.checkpoint()?;
    control.stage(Stage::Save, None);

    Ok(StagedModUpdates {
        directory,
        updates,
        installed: request
            .inputs
            .into_iter()
            .map(|input| input.installed)
            .collect(),
    })
}

#[cfg(test)]
#[path = "../../../../../../test/core/minecraft/modrinth/updates/stage.rs"]
mod tests;
