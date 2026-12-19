//! Stage a proposed fix outside game/mods. A Modrinth project or a release name
//! is a discovery hint. Only the loader declarations inside the JAR decide compatibility.
use super::*;
use crate::minecraft::{
    DownloadOptions, Job,
    diagnostics::{self, RepairTarget},
};

// Bound speculative downloads for projects with many releases or required dependencies.
const MAX_CANDIDATES: usize = 8;
const MAX_PER_PROJECT: usize = 4;
const MAX_CANDIDATE_BYTES: u64 = 512 * 1024 * 1024;

pub struct RepairRequest {
    pub directory: PathBuf,
    pub game: String,
    pub loader: Loader,
    pub build: Option<String>,
    pub installed: Vec<InstalledMod>,
    pub target: RepairTarget,
}

pub struct RepairFile {
    pub record: ModRecord,
    pub sha1: String,
}

pub struct PreparedRepair {
    request: RepairRequest,
    directory: TempDir,
    files: Vec<RepairFile>,
    // The previous file, the release reported by its hash, and that hash.
    original: Option<(ModRecord, String, String)>,
    requester_sha1: String,
}

impl Job<PreparedRepair> {
    pub fn start_repair(request: RepairRequest) -> Result<Self> {
        Self::spawn(
            DownloadOptions::default(),
            "modrinth-repair",
            move |control| prepare(request, control),
        )
    }
}

impl PreparedRepair {
    pub fn files(&self) -> &[RepairFile] {
        &self.files
    }

    pub fn original(&self) -> Option<(&ModRecord, &str)> {
        self.original
            .as_ref()
            .map(|(record, version, _)| (record, version.as_str()))
    }

    pub fn matches(
        &self,
        directory: &Path,
        game: &str,
        loader: Loader,
        build: Option<&str>,
    ) -> bool {
        self.request.directory == directory
            && self.request.game == game
            && self.request.loader == loader
            && self.request.build.as_deref() == build
    }

    /// Called again under the instance's mod lock after the confirmation dialog.
    pub fn verify(
        mut self,
        directory: &Path,
        mut installed: Vec<InstalledMod>,
    ) -> Result<(TempDir, Vec<RepairFile>, Option<(ModRecord, String)>)> {
        let req = &mut self.request;
        installed.sort_by(|a, b| a.record.filename.cmp(&b.record.filename));
        req.installed
            .sort_by(|a, b| a.record.filename.cmp(&b.record.filename));
        ensure!(
            req.directory == directory && req.installed == installed,
            tr!("依赖检查结果已变化，请重新检查")
        );
        let mods = directory.join("game/mods");
        verify_replacement(&mods.join(&req.target.requester), &self.requester_sha1)?;

        if let Some((old, _, hash)) = &self.original {
            verify_replacement(&mods.join(&old.filename), hash)?;
        }

        for file in &self.files {
            let path = self.directory.path().join(&file.record.filename);
            ensure!(
                std::fs::symlink_metadata(&path)?.is_file(),
                tr!("模组文件已更改")
            );
            verify_replacement(&path, &file.sha1)?;
        }

        self.request.audit(self.directory.path(), &self.files)?;

        Ok((
            self.directory,
            self.files,
            self.original.map(|(old, _, hash)| (old, hash)),
        ))
    }
}

impl RepairRequest {
    fn audit(&self, staged: &Path, files: &[RepairFile]) -> Result<()> {
        let req = self;
        let names = files
            .iter()
            .map(|file| file.record.filename.clone())
            .collect::<Vec<_>>();

        diagnostics::verify_repair(
            &req.directory.join("game/mods"),
            req.loader,
            &req.game,
            req.build.as_deref(),
            &req.target,
            staged,
            &names,
        )
    }
}

fn slugs(id: &str) -> Vec<String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return vec![];
    }

    let alias = match id {
        "cloth_config" | "cloth-config2" => "cloth-config",
        "fabric" => "fabric-api",
        "architectury" => "architectury-api",
        "forgeconfigapiport" => "forge-config-api-port",
        "yet_another_config_lib_v3" => "yacl",
        _ => id,
    };
    let mut values = vec![alias.to_owned()];

    for slug in [id.to_owned(), id.replace('_', "-")] {
        if !values.contains(&slug) {
            values.push(slug);
        }
    }

    values
}

fn prepare(req: RepairRequest, control: &Control) -> Result<PreparedRepair> {
    let mods = req.directory.join("game/mods");
    let target = &req.target;
    ensure!(
        valid_mod_filename(&target.requester)
            && req
                .installed
                .iter()
                .any(|i| i.enabled && i.record.filename == target.requester),
        tr!("依赖检查结果已变化，请重新检查")
    );
    let requester = updates::fingerprint(&mods.join(&target.requester), None, control)?;
    let parent = if target.replace.as_ref() == Some(&target.requester) {
        None
    } else {
        identify_mod_file(&mods, &target.requester, Some(&requester))?
    };

    let mut original = None;
    let mut sources = Vec::new();

    if let Some(name) = &target.replace {
        let item = req
            .installed
            .iter()
            .find(|i| i.enabled && i.record.filename == *name)
            .context(tr!("模组文件已更改"))?;
        ensure!(valid_mod_filename(name), tr!("模组文件名无效"));
        let identity = updates::fingerprint(&mods.join(name), None, control)?;
        let old = identify_mod_file(&mods, name, Some(&identity))?
            .context(tr!("Modrinth 无法识别原文件，不能安全替换"))?;
        sources.push(checked_id(&old.project_id)?.to_owned());
        original = Some((
            item.record.clone(),
            old.version_number,
            identity.sha1().to_owned(),
        ));
    } else {
        sources.extend(slugs(&target.dependency));
    }

    let mut required = BTreeMap::new();
    if let Some(parent) = parent.as_ref() {
        for dep in &parent.dependencies {
            if dep.dependency_type == "required"
                && let Some(project) = &dep.project_id
            {
                required.insert(checked_id(project)?.to_owned(), dep.version_id.as_deref());
            }
        }
    }

    if original.is_none() {
        sources.extend(
            required
                .keys()
                .filter(|id| !req.installed.iter().any(|i| &i.record.project_id == *id))
                .take(12)
                .cloned(),
        );
    }

    let mut seen = HashSet::new();
    let mut attempts = 0;
    let mut remaining = MAX_CANDIDATE_BYTES;
    let mut last = None;

    'projects: for source in sources {
        control.checkpoint()?;
        let project: DependencyProject = match api(&Url::parse(&format!("{API}/project/{source}"))?)
        {
            Ok(p) => p,
            Err(e) => {
                if original.is_some() {
                    return Err(e);
                }

                continue;
            }
        };

        if (original.is_some() || required.contains_key(&source)) && source != project.id {
            continue;
        }

        checked_id(&project.id)?;

        if !seen.insert(project.id.clone())
            || project.project_type != "mod"
            || project.client_side.as_deref() == Some("unsupported")
        {
            continue;
        }

        if let Some(existing) = req.installed.iter().find(|item| {
            item.record.project_id == project.id
                && Some(&item.record.filename) != target.replace.as_ref()
        }) {
            last = Some(anyhow::anyhow!(tr_format!(
                "请先核对已安装模组「{}」的版本和启停状态",
                existing.record.name
            )));
            continue;
        }

        let pin = required.get(&project.id).copied().flatten();
        let mut releases = versions(
            ProjectType::Mod,
            &project.id,
            Some(&req.game),
            Some(req.loader),
        )?;
        releases.retain(|v| {
            pin.is_none_or(|id| v.id == id)
                && original.as_ref().is_none_or(|(_, _, hash)| {
                    v.main_file()
                        .is_some_and(|f| !f.hashes.sha1.eq_ignore_ascii_case(hash))
                })
        });

        if target.replace.as_ref() != Some(&target.requester) {
            // Prefer releases matching the constraint, but labels often include MC or loader
            // prefixes.
            releases.sort_by_key(|v| match target.accepts(&v.version_number) {
                Some(true) => 0,
                None => 1,
                Some(false) => 2,
            });
        }

        let count = if required.contains_key(&source) && original.is_none() && required.len() > 1 {
            // The API lists several required projects but does not map them to loader IDs.
            1
        } else {
            MAX_PER_PROJECT
        };

        for version in releases.into_iter().take(count) {
            if attempts >= MAX_CANDIDATES {
                break 'projects;
            }

            attempts += 1;
            control.checkpoint()?;
            let install = InstallRequest {
                directory: req.directory.clone(),
                game: req.game.clone(),
                loader: req.loader,
                title: project.title.clone(),
                version,
                installed: req
                    .installed
                    .iter()
                    .filter(|item| Some(&item.record.filename) != target.replace.as_ref())
                    .cloned()
                    .collect(),
            };
            let (records, files) = match plan_install(&install, control) {
                Ok(plan) => plan,
                Err(e) => {
                    last = Some(e);
                    continue;
                }
            };
            let bytes = files
                .iter()
                .map(|f| f.size.unwrap_or(MAX_CANDIDATE_BYTES))
                .sum::<u64>();

            remaining = remaining
                .checked_sub(bytes)
                .context(tr!("候选文件过大，请在资源页手动选择版本"))?;
            control.checkpoint()?;
            let staged = stage_mod_files(&req.directory, &files, records, control)?;

            // InstallPlan stores records root first and file specs dependency first.
            let files = staged
                .records
                .into_iter()
                .zip(files.into_iter().rev())
                .map(|(record, spec)| {
                    ensure!(
                        spec.path == Path::new(&record.filename),
                        tr!("模组文件名无效")
                    );

                    Ok(RepairFile {
                        record,
                        sha1: spec.sha1,
                    })
                })
                .collect::<Result<Vec<_>>>()?;

            match req.audit(staged.directory.path(), &files) {
                Ok(()) => {
                    return Ok(PreparedRepair {
                        request: req,
                        directory: staged.directory,
                        files,
                        original,
                        requester_sha1: requester.sha1().to_owned(),
                    });
                }
                Err(e) => {
                    last = Some(e);
                }
            }
        }
    }

    Err(last.unwrap_or_else(|| anyhow::anyhow!(tr!("未找到通过本地依赖检查的 Modrinth 版本"))))
}
