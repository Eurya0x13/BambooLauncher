use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};

#[cfg(target_os = "android")]
use super::jna;
#[cfg(any(target_os = "android", test))]
use super::lwjgl;
#[cfg(target_os = "android")]
use super::os_version;
use super::{
    Control, Event, Layer, Loader, Phase, Request, Stage, asset_files, download, files, loaders,
    read_json, version_file,
};
use crate::minecraft::manifest::{
    Artifact, AssetIndex, ClientDownloads, JavaVersion, Library, Logging, NamedArtifact, Platform,
    Profile, library_path, safe_name,
};

// Decode both views in one pass. Explicit fields let serde skip unknown extensions
// without buffering them. Only loader layers may omit the library list.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaseDocument {
    id: String,
    downloads: ClientDownloads,
    asset_index: NamedArtifact,
    libraries: Vec<Library>,
    java_version: Option<JavaVersion>,
    logging: Option<Logging>,
    inherits_from: Option<String>,
    jar: Option<String>,
    main_class: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    minecraft_arguments: Option<String>,
    #[serde(default)]
    arguments: super::Arguments,
}

pub(super) fn read_base(
    cache: &Path,
    game_id: &str,
    base_json: &Path,
    checker: &ArtifactChecker,
) -> Result<(Profile, Layer)> {
    if let Some(record) = loaders::ProfileIntegrity::read(cache, game_id)? {
        checker.verify_recorded_file(base_json, &record.profile)?;
    }

    let document: BaseDocument = read_json(base_json)?;
    ensure!(
        document.id == game_id
            && document.inherits_from.is_none()
            && document
                .main_class
                .as_ref()
                .is_some_and(|value| !value.trim().is_empty() && !value.starts_with('-')),
        "原版启动资料与 Minecraft {game_id} 不符，或缺少入口类"
    );

    let official = Profile {
        id: document.id.clone(),
        downloads: document.downloads,
        asset_index: document.asset_index,
        libraries: document.libraries,
        java_version: document.java_version,
        logging: document.logging,
    };
    let base = Layer {
        id: document.id,
        inherits_from: document.inherits_from,
        jar: document.jar,
        main_class: document.main_class,
        kind: document.kind,
        minecraft_arguments: document.minecraft_arguments,
        arguments: document.arguments,
        libraries: Vec::new(),
    };

    Ok((official, base))
}

pub(super) fn resolve_base(
    cache: &Path,
    game_id: &str,
    control: &Control,
    report: &impl Fn(Event),
    checker: &ArtifactChecker,
) -> Result<(Profile, Layer)> {
    let base_json = version_file(cache, game_id, "json");
    let read = || read_base(cache, game_id, &base_json, checker);

    match read() {
        Ok(base) => Ok(base),
        Err(error) => {
            report(Event::PhaseStarted(Phase::Files));
            control.check_cancelled()?;
            let entry = super::super::version_catalog(control)
                .with_context(|| format!("无法恢复 Minecraft {game_id} 的启动资料：{error:#}"))?
                .into_iter()
                .find(|entry| entry.id == game_id)
                .context("官方目录未找到当前 Minecraft 版本")?;
            checker.repair(&files::FileSpec::new(
                base_json.strip_prefix(cache)?.to_owned(),
                format!("{game_id}.json"),
                entry.url,
                entry.sha1.clone(),
                None,
            ))?;
            loaders::ProfileIntegrity::remember_vanilla(cache, game_id, &entry.sha1, control)?;

            read()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_loader_layer(
    request: &Request,
    cache: &Path,
    official: &Profile,
    game_id: &str,
    launch_id: &str,
    required: u8,
    runtime: &super::platform::Runtime,
    platform: &Platform,
    os: &str,
    control: &Control,
    report: &impl Fn(Event),
    checker: &mut ArtifactChecker<'_>,
) -> Result<Option<Layer>> {
    if launch_id == game_id && request.loader == Loader::Vanilla {
        return Ok(None);
    }

    let checked_before = checker.checked;
    let (layer, downloads) = match checker.loader_layer(game_id, launch_id, platform, os) {
        Ok(layer) => layer,
        Err(error) => {
            control.checkpoint()?;

            let Some(build) = request
                .loader_build
                .as_deref()
                .filter(|build| !build.is_empty())
            else {
                return Err(error).context(tr!("实例缺少已安装的加载器版本，无法自动修复"));
            };

            checker.checked = checked_before;
            checker.verified_outputs.clear();
            report(Event::LoaderRepairStarted(format!(
                "{} {build}",
                request.loader.label()
            )));
            let mut plan = loaders::prepare(
                cache,
                game_id,
                &super::super::LoaderSelection {
                    loader: request.loader,
                    build: build.to_owned(),
                    java: Some(required),
                },
                platform,
                control,
            )
            .with_context(|| format!("无法恢复加载器：{error:#}"))?;
            ensure!(
                launch_id == game_id || plan.id == launch_id,
                "修复选到的加载器版本与实例不匹配：{}，预期 {launch_id}",
                plan.id
            );

            for file in &plan.files {
                if file.cached(&cache.join(&file.path), control)?.is_none() {
                    checker.repair(file)?;
                }
            }

            let mut generated = Default::default();
            if let Some(script) = &plan.script {
                let client = version_file(cache, game_id, "jar");
                checker.check(&client, Some(&official.downloads.client))?;
                let mappings =
                    plan.mappings(game_id, official.downloads.client_mappings.as_ref())?;
                let mapping_path = mappings.as_ref().map(|file| cache.join(&file.path));

                if let Some(file) = mappings
                    && file.cached(&cache.join(&file.path), control)?.is_none()
                {
                    checker.repair(&file)?;
                }

                generated = script
                    .run(
                        cache,
                        game_id,
                        &client,
                        mapping_path.as_deref(),
                        #[cfg(target_os = "android")]
                        Some(required),
                        #[cfg(not(target_os = "android"))]
                        &runtime.runtime,
                        control,
                    )
                    .with_context(|| format!("重新生成 {} 的安装产物", plan.id))?;
            }

            #[cfg(target_os = "android")]
            let _ = runtime;

            plan.write_profile(cache, generated, control)?;
            let layer = checker.loader_layer(game_id, &plan.id, platform, os)?;
            report(Event::LoaderRepairFinished);

            layer
        }
    };

    checker.loader_downloads(downloads)?;

    Ok(Some(layer))
}

pub(super) struct ArtifactChecker<'a> {
    pub(super) cache: &'a Path,
    pub(super) control: &'a Control,
    pub(super) report: &'a dyn Fn(Event),
    pub(super) integrity: bool,
    pub(super) inspect_only: bool,
    pub(super) checked: usize,
    pub(super) total: Option<usize>,
    pub(super) last_update: Option<Instant>,
    pub(super) verified_outputs: HashMap<PathBuf, files::FileDigest>,
}

impl ArtifactChecker<'_> {
    pub(super) fn loader_layer(
        &mut self,
        game: &str,
        id: &str,
        platform: &Platform,
        os: &str,
    ) -> Result<(Layer, BTreeMap<PathBuf, loaders::RecordedDownload>)> {
        ensure!(id != game, "实例缺少加载器启动配置");
        let path = version_file(self.cache, id, "json");
        self.report_file(&self.label(&path));
        let record = loaders::ProfileIntegrity::read(self.cache, id)?;
        if let Some(record) = &record {
            self.verify_recorded_file(&path, &record.profile)?;
        }

        let layer: Layer = read_json(&path)?;
        ensure!(
            layer.id == id
                && layer.inherits_from.as_deref() == Some(game)
                && layer
                    .main_class
                    .as_ref()
                    .is_some_and(|value| !value.trim().is_empty() && !value.starts_with('-')),
            "加载器启动资料与 Minecraft {game} 不匹配，或缺少入口类"
        );
        self.checked += 1;

        let downloads = if let Some(record) = record {
            for (relative, digest) in record.outputs {
                let path = self.cache.join(relative);
                self.report_file(&self.label(&path));
                self.verify_recorded_file(&path, &digest)?;
                self.checked += 1;
                self.verified_outputs.insert(path, digest);
            }

            record.downloads
        } else {
            // Installations made before the integrity record existed still list known generated
            // artifacts in the profile.
            for library in &layer.libraries {
                let Some((regular, native)) = library.launch_files(platform, os)? else {
                    continue;
                };

                for artifact in regular
                    .into_iter()
                    .chain(native)
                    .filter(|artifact| artifact.url.is_empty())
                {
                    let path = self.cache.join("libraries").join(library_path(
                        artifact.path.as_deref().context("加载器产物缺少文件路径")?,
                    )?);
                    let digest = files::FileDigest {
                        sha1: artifact.sha1.clone(),
                        size: artifact.size,
                    };
                    self.report_file(&self.label(&path));
                    self.verify_recorded_file(&path, &digest)?;
                    self.checked += 1;
                    self.verified_outputs.insert(path, digest);
                }

                if !library.has_downloads()
                    && library.url.as_deref().is_none_or(str::is_empty)
                    && library.checksums.is_empty()
                {
                    let path = self
                        .cache
                        .join("libraries")
                        .join(loaders::coordinate_path(&library.name)?);
                    ensure!(
                        self.legacy_file_valid(&path, None),
                        "加载器嵌入依赖缺失或损坏：{}",
                        path.display()
                    );
                }
            }

            BTreeMap::new()
        };

        Ok((layer, downloads))
    }

    pub(super) fn loader_downloads(
        &mut self,
        downloads: BTreeMap<PathBuf, loaders::RecordedDownload>,
    ) -> Result<()> {
        let specs: Vec<_> = downloads
            .iter()
            .map(|(path, download)| {
                files::FileSpec::new(
                    path.clone(),
                    path.display().to_string(),
                    download.url.clone(),
                    download.digest.sha1.clone(),
                    Some(download.digest.size),
                )
            })
            .collect();
        self.check_batch(Stage::Loader, specs)?;

        for (path, download) in downloads {
            self.verified_outputs
                .insert(self.cache.join(path), download.digest);
        }

        Ok(())
    }

    pub(super) fn check_batch(&mut self, stage: Stage, specs: Vec<files::FileSpec>) -> Result<()> {
        if specs.is_empty() {
            return Ok(());
        }

        if self.inspect_only {
            let mut buffer = [0; files::BUFFER_SIZE];
            for spec in &specs {
                self.control.checkpoint()?;
                ensure!(
                    spec.cached_with_buffer(
                        &self.cache.join(&spec.path),
                        self.control,
                        Some(&mut buffer)
                    )?
                    .is_some(),
                    tr_format!("文件缺失或损坏 - {}", spec.label)
                );
                self.checked += 1;
            }

            return Ok(());
        }

        let count = specs.len();
        download::repair_batch(
            self.cache,
            self.control,
            stage,
            specs,
            self.integrity,
            |progress| {
                (self.report)(Event::FilesChecked {
                    count: self.checked + progress.files,
                    total: self.total,
                    file: progress.file,
                });
            },
        )?;
        self.checked += count;

        Ok(())
    }

    pub(super) fn verify_recorded_file(
        &self,
        path: &Path,
        digest: &files::FileDigest,
    ) -> Result<()> {
        self.control.checkpoint()?;
        ensure!(
            fs::metadata(path)
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() == digest.size),
            "游戏文件缺失或大小异常：{}",
            path.display()
        );

        if self.integrity {
            files::verify(path, &digest.sha1, Some(digest.size), self.control)
                .with_context(|| format!("游戏文件校验失败：{}", path.display()))?;
        }

        Ok(())
    }

    pub(super) fn repair(&self, spec: &files::FileSpec) -> Result<()> {
        ensure!(
            !self.inspect_only,
            tr_format!("文件缺失或损坏 - {}", spec.label)
        );
        self.control.checkpoint()?;
        (self.report)(Event::RepairStarted {
            file: spec.label.clone(),
            total: spec.size,
        });
        let last_update = Cell::new(Instant::now());
        spec.repair(self.cache, self.control, &|event| match event {
            files::TransferEvent::Bytes(bytes) => {
                if bytes == 0 || last_update.get().elapsed() >= Duration::from_millis(100) {
                    last_update.set(Instant::now());
                    (self.report)(Event::RepairBytes(bytes));
                }
            }
            files::TransferEvent::Verifying => (self.report)(Event::RepairVerifying),
        })
        .with_context(|| format!("修复游戏文件 {}", spec.path.display()))?;
        (self.report)(Event::RepairFinished);

        Ok(())
    }

    pub(super) fn check(&mut self, path: &Path, artifact: Option<&Artifact>) -> Result<()> {
        self.control.checkpoint()?;

        if self.has_verified(path, artifact) {
            return Ok(());
        }

        let label = self.label(path);
        self.report_file(&label);
        let metadata = fs::metadata(path)
            .ok()
            .filter(|metadata| metadata.is_file());

        if let Some(artifact) = artifact.filter(|artifact| {
            metadata
                .as_ref()
                .is_none_or(|metadata| metadata.len() != artifact.size)
                || (self.integrity
                    && files::verify(path, &artifact.sha1, Some(artifact.size), self.control)
                        .is_err())
        }) {
            ensure!(
                !artifact.url.is_empty(),
                "游戏文件缺失或损坏且没有下载地址：{}。请重新安装对应版本。",
                path.display()
            );
            self.repair(&files::FileSpec::artifact(
                path.strip_prefix(self.cache)?.to_owned(),
                label,
                artifact.clone(),
            ))?;
        } else {
            ensure!(
                metadata.is_some_and(|metadata| artifact.is_some() || metadata.len() != 0),
                "游戏文件缺失或为空：{}。请重新安装对应版本后重试",
                path.display()
            );
        }

        self.checked += 1;

        Ok(())
    }

    fn has_verified(&self, path: &Path, artifact: Option<&Artifact>) -> bool {
        self.verified_outputs.get(path).is_some_and(|digest| {
            artifact.is_none_or(|file| {
                file.size == digest.size && file.sha1.eq_ignore_ascii_case(&digest.sha1)
            })
        })
    }

    fn label(&self, path: &Path) -> String {
        path.strip_prefix(self.cache)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn queue_artifact(
        &mut self,
        path: &Path,
        artifact: Option<&Artifact>,
        batch: &mut BTreeMap<PathBuf, files::FileSpec>,
    ) -> Result<()> {
        self.control.checkpoint()?;

        if self.has_verified(path, artifact) {
            return Ok(());
        }

        let Some(artifact) =
            artifact.filter(|file| !file.url.is_empty() && files::valid_hash(&file.sha1))
        else {
            return self.check(path, artifact);
        };

        let relative = path.strip_prefix(self.cache)?;

        if let Some(queued) = batch.get(relative) {
            ensure!(
                queued.size == Some(artifact.size)
                    && queued.sha1.eq_ignore_ascii_case(&artifact.sha1),
                "游戏文件的下载校验信息不一致：{}",
                path.display()
            );
        } else {
            batch.insert(
                relative.to_owned(),
                files::FileSpec::artifact(relative.to_owned(), self.label(path), artifact.clone()),
            );
        }

        Ok(())
    }

    fn check_legacy(&mut self, path: &Path, library: &Library) -> Result<()> {
        self.control.checkpoint()?;
        self.report_file(&library.name);
        let hash = library
            .checksums
            .first()
            .filter(|hash| files::valid_hash(hash));

        if self
            .verified_outputs
            .get(path)
            .is_some_and(|digest| hash.is_none_or(|hash| hash.eq_ignore_ascii_case(&digest.sha1)))
        {
            return Ok(());
        }

        if !self.legacy_file_valid(path, hash.map(String::as_str)) {
            self.control.checkpoint()?;
            ensure!(
                library.url.as_ref().is_some_and(|url| !url.is_empty()) || hash.is_some(),
                "游戏依赖缺失或损坏且没有可验证的下载地址：{}。请重新安装对应加载器。",
                path.display()
            );
            ensure!(
                !self.inspect_only,
                tr_format!("文件缺失或损坏 - {}", library.name)
            );
            self.repair(&loaders::legacy_library(
                library,
                loaders::MOJANG_MAVEN,
                self.control,
            )?)?;
        }

        self.checked += 1;

        Ok(())
    }

    fn legacy_file_valid(&self, path: &Path, hash: Option<&str>) -> bool {
        fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
            && (!self.integrity
                || hash.map_or_else(
                    || {
                        path.extension().is_none_or(|extension| extension != "jar")
                            || File::open(path).is_ok_and(|file| zip::ZipArchive::new(file).is_ok())
                    },
                    |hash| files::verify(path, hash, None, self.control).is_ok(),
                ))
    }

    fn report_file(&mut self, name: &str) {
        if self
            .last_update
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(100))
        {
            self.last_update = Some(Instant::now());
            (self.report)(Event::FilesChecked {
                count: self.checked,
                total: self.total,
                file: Some(name.to_owned()),
            });
        }
    }

    pub(super) fn finish_files(&mut self, phase: Phase) {
        (self.report)(Event::FilesChecked {
            count: self.checked,
            total: self.total,
            file: None,
        });
        (self.report)(Event::PhaseFinished(phase, String::new()));
        self.checked = 0;
        self.total = None;
        self.last_update = None;
    }
}

pub(super) struct Classpath {
    pub(super) value: String,
    #[cfg(target_os = "android")]
    pub(super) jna_dispatch: Option<&'static str>,
    #[cfg(target_os = "android")]
    pub(super) lwjgl: lwjgl::Lwjgl,
}

pub(super) struct LaunchLibrary<'a> {
    pub(super) library: &'a Library,
    pub(super) regular: Option<&'a Artifact>,
    pub(super) native: Option<&'a Artifact>,
}

fn launch_libraries<'a>(
    base: &'a [Library],
    loader: Option<&'a Layer>,
    platform: &Platform,
    os_version: &str,
) -> Result<Vec<LaunchLibrary<'a>>> {
    let mut keys = HashSet::new();
    let mut libraries = Vec::new();

    for library in loader
        .into_iter()
        .flat_map(|layer| &layer.libraries)
        .chain(base)
    {
        let Some((regular, native)) = library.launch_files(platform, os_version)? else {
            continue;
        };

        let mut coordinate = library.name.split(':');
        let group = coordinate.next();
        let artifact = coordinate.next();

        coordinate.next();
        let key = (group, artifact, coordinate.next());
        if keys.insert(key) {
            libraries.push(LaunchLibrary {
                library,
                regular,
                native,
            });
        }
    }

    Ok(libraries)
}

#[cfg(any(target_os = "android", test))]
pub(super) fn android_dependencies<'a>(
    base_id: &str,
    base: &'a [Library],
    loader: Option<(&'a Layer, Loader)>,
    platform: &Platform,
    os_version: &str,
) -> Result<(Vec<LaunchLibrary<'a>>, lwjgl::Lwjgl)> {
    let mut libraries =
        launch_libraries(base, loader.map(|(layer, _)| layer), platform, os_version)?;
    let legacy_client = match loader {
        None => Some(base_id),
        Some((layer, Loader::Forge))
            if layer.inherits_from.as_deref() == Some(base_id)
                && layer.main_class.as_deref() == Some("net.minecraft.launchwrapper.Launch") =>
        {
            Some(base_id)
        }
        _ => None,
    };
    let lwjgl = lwjgl::Lwjgl::select(&mut libraries, legacy_client)?;

    Ok((libraries, lwjgl))
}

#[cfg(target_os = "android")]
pub fn check_android_profile(
    base: &Profile,
    loader: Option<(&[u8], Loader)>,
) -> Result<Vec<files::FileSpec>> {
    let loader = loader
        .map(|(bytes, loader)| serde_json::from_slice::<Layer>(bytes).map(|layer| (layer, loader)))
        .transpose()?;
    let (libraries, _) = android_dependencies(
        &base.id,
        &base.libraries,
        loader.as_ref().map(|(layer, loader)| (layer, *loader)),
        &Platform::current()?,
        &os_version(),
    )?;

    libraries
        .iter()
        .filter_map(|entry| lwjgl::compatibility_jar(&entry.library.name))
        .map(|artifact| {
            let path = library_path(artifact.path.as_deref().context("依赖库缺少文件路径")?)?;
            let name = path.file_name().context("依赖库缺少文件名")?;

            Ok(files::FileSpec::artifact(
                Path::new("libraries").join(&path),
                name.to_string_lossy().into_owned(),
                artifact.clone(),
            ))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn classpath(
    cache: &Path,
    profile: &Profile,
    base: &Layer,
    loader: Option<(&Layer, Loader)>,
    platform: &Platform,
    os_version: &str,
    natives: &Path,
    checker: &mut ArtifactChecker<'_>,
) -> Result<Classpath> {
    #[cfg(target_os = "android")]
    let (libraries, lwjgl) =
        android_dependencies(&base.id, &profile.libraries, loader, platform, os_version)?;
    let loader = loader.map(|(layer, _)| layer);
    #[cfg(not(target_os = "android"))]
    let libraries = launch_libraries(&profile.libraries, loader, platform, os_version)?;
    #[cfg(target_os = "android")]
    let jna_dispatch = jna::dispatch_library(libraries.iter().filter_map(|entry| {
        (entry.regular.is_some() || !entry.library.has_downloads())
            .then_some(entry.library.name.as_str())
    }));

    let mut classpath = Vec::new();
    let mut pending = BTreeMap::new();
    #[cfg(not(target_os = "android"))]
    let mut native_jars = Vec::new();

    for LaunchLibrary {
        library,
        regular,
        native,
    } in libraries
    {
        if let Some(artifact) = regular {
            let path = cache.join("libraries").join(library_path(
                artifact.path.as_deref().context("依赖库缺少文件路径")?,
            )?);
            checker.queue_artifact(&path, Some(artifact), &mut pending)?;
            classpath.push(path);
        } else if !library.has_downloads() {
            let path = cache
                .join("libraries")
                .join(loaders::coordinate_path(&library.name)?);
            checker.check_legacy(&path, library)?;
            classpath.push(path);
        }

        #[cfg(not(target_os = "android"))]
        if let Some(native) = native {
            let path = cache.join("libraries").join(library_path(
                native.path.as_deref().context("本机依赖缺少文件路径")?,
            )?);
            checker.queue_artifact(&path, Some(native), &mut pending)?;
            native_jars.push((path, library.extraction_excludes()));
        }

        #[cfg(target_os = "android")]
        let _ = (native, natives);
    }

    let jar = loader
        .and_then(|layer| layer.jar.as_deref())
        .or(base.jar.as_deref())
        .unwrap_or(&base.id);
    let jar = safe_name(jar)?;
    let client = version_file(cache, jar, "jar");

    checker.queue_artifact(
        &client,
        (jar == base.id).then_some(&profile.downloads.client),
        &mut pending,
    )?;
    checker.check_batch(Stage::Libraries, pending.into_values().collect())?;

    #[cfg(not(target_os = "android"))]
    for (path, excludes) in native_jars {
        if checker.inspect_only {
            continue;
        }

        extract_natives(&path, natives, excludes, checker.control)
            .with_context(|| format!("解压本机依赖 {}", path.display()))?;
    }

    classpath.push(client);
    let value = std::env::join_paths(classpath)
        .context("组合游戏依赖的 classpath")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("classpath 路径包含无效字符"))?;

    Ok(Classpath {
        value,
        #[cfg(target_os = "android")]
        jna_dispatch,
        #[cfg(target_os = "android")]
        lwjgl,
    })
}

#[cfg(not(target_os = "android"))]
fn extract_natives(
    jar: &Path,
    natives: &Path,
    excludes: &[String],
    control: &Control,
) -> Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(jar)?)?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let name = file.name()?;

        if file.is_dir()
            || name.starts_with("META-INF/")
            || excludes.iter().any(|prefix| name.starts_with(prefix))
        {
            continue;
        }

        ensure!(!file.is_symlink(), "本机依赖包含链接 {name}");
        let path = natives.join(files::archive_path(&name)?);
        let size = file.size();
        ensure!(size <= files::ARTIFACT_LIMIT, "本机依赖文件过大");
        files::publish(&path, &mut file, None, Some(size), control)?;
    }

    Ok(())
}

pub(super) struct GameAssets {
    pub(super) id: String,
    pub(super) directory: PathBuf,
    pub(super) index: AssetIndex,
}

pub(super) fn game_assets(
    cache: &Path,
    game: &Path,
    profile: &Profile,
    checker: &mut ArtifactChecker<'_>,
) -> Result<GameAssets> {
    let index_id = safe_name(&profile.asset_index.id)?;
    let assets = cache.join("assets");
    let index_file = assets.join("indexes").join(format!("{index_id}.json"));

    checker.check(&index_file, Some(&profile.asset_index.artifact))?;
    let index: AssetIndex = match read_json(&index_file) {
        Err(error) if !checker.integrity => {
            let spec = files::FileSpec::artifact(
                index_file.strip_prefix(cache)?.to_owned(),
                format!("{index_id}.json"),
                profile.asset_index.artifact.clone(),
            );
            checker
                .repair(&spec)
                .with_context(|| format!("无法恢复资源索引：{error:#}"))?;
            read_json(&index_file)?
        }
        result => result?,
    };

    // Legacy clients read these files by names instead of object hashes.
    let virtual_root = index
        .virtual_assets
        .then(|| assets.join("virtual").join(index_id));
    let resources = index.map_to_resources.then(|| game.join("resources"));
    let objects = asset_files(&index)?;

    checker.total = Some(
        checker.checked
            + objects.len()
            + (usize::from(virtual_root.is_some()) + usize::from(resources.is_some()))
                * index.objects.len(),
    );
    checker
        .check_batch(Stage::Assets, objects)
        .context("检查游戏资源")?;
    checker.last_update = None;

    for (root, managed) in virtual_root
        .iter()
        .map(|root| (root, true))
        .chain(resources.iter().map(|root| (root, false)))
    {
        for (name, object) in &index.objects {
            checker.control.checkpoint()?;
            let hash = object.hash.to_ascii_lowercase();
            let path = root.join(files::archive_path(name)?);
            checker.report_file(name);

            if !path.is_file()
                || (managed
                    && checker.integrity
                    && files::verify(&path, &hash, Some(object.size), checker.control).is_err())
            {
                ensure!(
                    !checker.inspect_only,
                    tr_format!("文件缺失或损坏 - {}", name)
                );
                let source = assets.join("objects").join(&hash[..2]).join(&hash);
                let mut source =
                    File::open(&source).with_context(|| format!("缺少旧版游戏资源 {name}"))?;
                files::publish(
                    &path,
                    &mut source,
                    Some(&hash),
                    Some(object.size),
                    checker.control,
                )?;
            }

            checker.checked += 1;
        }
    }

    Ok(GameAssets {
        id: index_id.to_owned(),
        directory: virtual_root.or(resources).unwrap_or(assets),
        index,
    })
}
