use std::{collections::HashMap, path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result, ensure};
use url::Url;

use super::{
    API, Control, Dependency, DependencyProject, FileSpec, InstalledMod, Loader,
    MAX_MODS_PER_INSTALL, ModRecord, ProjectType, Stage, StagedMods, Version, api, checked_id,
    stage_mod_files, versions,
};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct InstallRequest {
    pub directory: PathBuf,
    pub game: String,
    pub loader: Loader,
    pub title: String,
    pub version: Arc<Version>,
    pub installed: Vec<InstalledMod>,
}

struct InstallPlan<'a> {
    request: &'a InstallRequest,
    installed: HashMap<&'a str, &'a InstalledMod>,
    control: &'a Control,
    resolved: HashMap<String, String>,
    files: Vec<FileSpec>,
    records: Vec<ModRecord>,
    conflicts: Vec<(String, Dependency)>,
}

impl InstallPlan<'_> {
    fn installed_version(&self, project: &str) -> Option<&InstalledMod> {
        self.installed.get(project).copied()
    }

    fn add(&mut self, title: &str, version: &Version) -> Result<()> {
        self.control.checkpoint()?;
        ensure!(
            version.compatible(&self.request.game, self.request.loader),
            "「{title}」的版本 {} 与目标实例不兼容",
            version.version_number
        );

        if let Some(resolved) = self.resolved.get(&version.project_id) {
            ensure!(resolved == &version.id, "「{title}」需要两个不同的版本");
            return Ok(());
        }

        if let Some(item) = self.installed_version(&version.project_id) {
            ensure!(
                item.record.version_id == version.id && item.enabled,
                "「{title}」需要启用兼容版本 {}，当前为 {}",
                version.version_number,
                item.record.version
            );
            return Ok(());
        }

        ensure!(
            self.resolved.len() < MAX_MODS_PER_INSTALL,
            "此模组的依赖数量过多"
        );
        let file = version.main_file().context("没有可安装的主 JAR 文件")?;
        self.resolved
            .insert(version.project_id.clone(), version.id.clone());

        for dependency in &version.dependencies {
            match dependency.dependency_type.as_str() {
                "required" => self.add_required(dependency)?,
                "incompatible" => self.conflicts.push((title.to_owned(), dependency.clone())),
                _ => {}
            }
        }

        self.files.push(FileSpec::new(
            PathBuf::from(&file.filename),
            file.filename.clone(),
            file.url.clone(),
            file.hashes.sha1.clone(),
            Some(file.size),
        ));
        self.records.push(ModRecord {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            name: title.to_owned(),
            version: version.version_number.clone(),
            filename: file.filename.clone(),
        });

        Ok(())
    }

    fn add_required(&mut self, dependency: &Dependency) -> Result<()> {
        self.control.checkpoint()?;

        if let Some(project) = dependency.project_id.as_deref() {
            if let Some(id) = self.resolved.get(project) {
                ensure!(
                    dependency
                        .version_id
                        .as_ref()
                        .is_none_or(|expected| expected == id),
                    "模组依赖需要同一项目的不同版本"
                );
                return Ok(());
            }

            if let Some(item) = self.installed_version(project) {
                ensure!(
                    item.enabled
                        && dependency
                            .version_id
                            .as_ref()
                            .is_none_or(|expected| expected == &item.record.version_id),
                    "请先启用「{}」的所需版本，当前为 {}",
                    item.record.name,
                    item.record.version
                );
                return Ok(());
            }
        }

        let version = if let Some(id) = dependency.version_id.as_deref() {
            let id = checked_id(id)?;
            let version: Version = api(&Url::parse(&format!("{API}/version/{id}"))?)?;
            ensure!(
                version.id == id
                    && dependency
                        .project_id
                        .as_ref()
                        .is_none_or(|id| id == &version.project_id),
                "Modrinth 返回了不匹配的依赖版本"
            );
            Arc::new(version)
        } else if let Some(project) = dependency.project_id.as_deref() {
            versions(
                ProjectType::Mod,
                project,
                Some(&self.request.game),
                Some(self.request.loader),
            )?
            .into_iter()
            .next()
            .with_context(|| format!("必需依赖 {project} 没有兼容版本"))?
        } else {
            anyhow::bail!(
                "必需依赖 {} 缺少 Modrinth 项目或版本",
                dependency.file_name.as_deref().unwrap_or("（未命名）")
            );
        };

        let project = checked_id(&version.project_id)?;
        let details: DependencyProject = api(&Url::parse(&format!("{API}/project/{project}"))?)?;

        ensure!(
            details.id == project
                && details.project_type == "mod"
                && details.client_side.as_deref() != Some("unsupported"),
            "「{}」无法作为客户端模组安装",
            details.title
        );

        self.add(&details.title, &version)
    }

    fn check_conflicts(&self) -> Result<()> {
        for (title, dependency) in &self.conflicts {
            let matches = |project: &str, version: &str| {
                (dependency.project_id.is_some() || dependency.version_id.is_some())
                    && dependency
                        .project_id
                        .as_deref()
                        .is_none_or(|id| id == project)
                    && dependency
                        .version_id
                        .as_deref()
                        .is_none_or(|id| id == version)
            };
            let planned = self
                .records
                .iter()
                .find(|item| matches(&item.project_id, &item.version_id));
            let installed = self.request.installed.iter().find(|item| {
                item.enabled && matches(&item.record.project_id, &item.record.version_id)
            });

            if let Some(name) = planned
                .map(|item| &item.name)
                .or_else(|| installed.map(|item| &item.record.name))
            {
                anyhow::bail!("「{title}」与「{name}」冲突");
            }
        }

        Ok(())
    }
}

pub fn stage_install(request: InstallRequest, control: &Control) -> Result<StagedMods> {
    let (records, files) = plan_install(&request, control)?;
    stage_mod_files(&request.directory, &files, records, control)
}

pub(super) fn plan_install(
    request: &InstallRequest,
    control: &Control,
) -> Result<(Vec<ModRecord>, Vec<FileSpec>)> {
    control.stage(Stage::Metadata, None);
    let mut plan = InstallPlan {
        request,
        installed: request
            .installed
            .iter()
            .rev()
            .map(|item| (item.record.project_id.as_str(), item))
            .collect(),
        control,
        resolved: HashMap::new(),
        files: Vec::new(),
        records: Vec::new(),
        conflicts: Vec::new(),
    };
    plan.add(&request.title, &request.version)?;
    plan.check_conflicts()?;
    plan.records.reverse();

    if let Ok(root) = crate::minecraft::data_dir() {
        crate::minecraft::local_mods::LocalModFiles::attach(
            &root,
            Some(&request.directory),
            &mut plan.files,
            control,
        )?;
    }

    Ok((plan.records, plan.files))
}
