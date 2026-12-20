#[cfg_attr(not(target_os = "android"), macro_use)]
extern crate bamboo_i18n;

use anyhow::{Context as _, Result, ensure};
use bamboo_install::{Control, Stage, download, files::FileSpec};
#[cfg(not(target_os = "android"))]
use bamboo_instance::settings;
use bamboo_instance::{
    Loader, LoaderSelection,
    manifest::{self, Platform, Profile, Version, java_requirement, library_path, safe_name},
    settings::GameDownloadSource,
};
#[cfg(not(target_os = "android"))]
use bamboo_java::java;
#[cfg(target_os = "android")]
use bamboo_launch::launch;
use bamboo_loaders as loaders;
use bamboo_platform::data_dir;
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

pub fn required_java_for(version: &Version, source: GameDownloadSource) -> Result<Option<u8>> {
    let root = data_dir()?.join("minecraft");
    let profile = read_profile(version, &root, &Control::with_source(source))?;
    #[cfg(target_os = "android")]
    launch::check_android_profile(&profile, None)?;

    Ok(java_requirement(&profile))
}

pub struct InstalledVersion {
    pub required_java: Option<u8>,
    pub launch_version: String,
}

fn read_profile(version: &Version, root: &Path, control: &Control) -> Result<Profile> {
    let version_id = safe_name(&version.id)?;
    let version_dir = Path::new("versions").join(version_id);
    let label = format!("{version_id}.json");
    let profile_file = FileSpec::new(
        version_dir.join(&label),
        label,
        version.url.clone(),
        version.sha1.clone(),
        None,
    );

    control.stage(Stage::Metadata, Some(profile_file.label.clone()));
    profile_file.fetch(root, control, None)?;
    let profile: Profile =
        serde_json::from_reader(BufReader::new(File::open(root.join(&profile_file.path))?))
            .context("解析 Minecraft 版本资料")?;
    ensure!(profile.id == version_id, "官方版本资料的版本号不匹配");
    loaders::ProfileIntegrity::remember_vanilla(root, version_id, &version.sha1, control)?;

    Ok(profile)
}

pub fn install(
    version: &Version,
    loader: Option<&LoaderSelection>,
    root: &Path,
    pack_files: Option<(&Path, &[FileSpec])>,
    #[cfg(not(target_os = "android"))] selected_java: &settings::JavaChoice,
    control: &Control,
) -> Result<InstalledVersion> {
    let platform = Platform::current()?;
    let mut profile = read_profile(version, root, control)?;
    let version_id = version.id.as_str();
    let version_dir = Path::new("versions").join(version_id);
    let required_java = java_requirement(&profile);
    let index_id = safe_name(&profile.asset_index.id)?;
    let index = FileSpec::artifact(
        Path::new("assets")
            .join("indexes")
            .join(format!("{index_id}.json")),
        format!("资源索引 {index_id}.json"),
        profile.asset_index.artifact.clone(),
    );
    let client = FileSpec::artifact(
        version_dir.join(format!("{version_id}.jar")),
        format!("{version_id}.jar"),
        profile.downloads.client.clone(),
    );

    let vanilla = if loader.is_none() {
        installation_libraries(&mut profile, &platform, None)?
    } else {
        Vec::new()
    };

    let mut groups = vec![
        download::Group {
            root,
            stage: Stage::Client,
            files: std::slice::from_ref(&client),
        },
        download::Group {
            root,
            stage: Stage::Libraries,
            files: &vanilla,
        },
    ];

    if let Some((root, files)) = pack_files {
        groups.push(download::Group {
            root,
            stage: Stage::PackFiles,
            files,
        });
    }

    let has_processors = loader.is_some_and(|s| {
        matches!(
            s.loader,
            Loader::Forge | Loader::NeoForge | Loader::OptiFine
        )
    });
    let prepared = download::install(
        root,
        &index,
        &groups,
        loader.is_some(),
        has_processors,
        control,
        |dependencies| {
            std::thread::scope(|scope| {
                #[cfg(not(target_os = "android"))]
                let java = scope.spawn(|| {
                    download::prepare_step(control, || {
                        let runtime = java::resolve_runtime(
                            &root.with_file_name("runtimes"),
                            selected_java,
                            required_java.unwrap_or(8),
                            control,
                        )
                        .context(tr!("准备游戏所需 Java"))?;

                        if required_java.unwrap_or(8) == 8
                            && loader.is_some_and(|s| {
                                matches!(s.loader, Loader::LiteLoader | Loader::OptiFine)
                            })
                        {
                            ensure!(runtime.major == 8, tr!("此独立加载器需要使用 Java 8"));
                        }

                        download::runtime_ready(control);
                        Ok::<_, anyhow::Error>(runtime)
                    })
                });
                #[cfg(target_os = "android")]
                let _ = scope;

                let prepared = download::prepare_step(control, || {
                    let Some(selection) = loader else {
                        drop(dependencies);
                        return Ok::<_, anyhow::Error>(None);
                    };

                    let plan = loaders::prepare(root, version_id, selection, &platform, control)
                        .with_context(|| {
                            format!(
                                "准备 {} {} 的安装配置",
                                selection.loader.label(),
                                selection.build
                            )
                        })?;
                    let mappings =
                        plan.mappings(version_id, profile.downloads.client_mappings.as_ref())?;
                    let mut loader_files = plan.files.clone();

                    if let Some(file) = &mappings {
                        loader_files.retain(|other| other.path != file.path);
                        loader_files.push(file.clone());
                    }

                    let mut libraries =
                        installation_libraries(&mut profile, &platform, Some((&plan, selection)))?;

                    // Layers with a shared destination have a real ordering constraint.
                    let overrides: HashSet<_> =
                        loader_files.iter().map(|file| &file.path).collect();
                    libraries.retain(|file| !overrides.contains(&file.path));
                    dependencies.discovered(&libraries, &loader_files)?;

                    Ok(Some((plan, mappings)))
                });
                #[cfg(not(target_os = "android"))]
                let runtime = java.join().expect("Java preparation worker");
                let prepared = prepared?;
                #[cfg(not(target_os = "android"))]
                let runtime = runtime?;

                let Some((plan, mappings)) = prepared else {
                    return Ok(None);
                };

                let generated = if let Some(script) = &plan.script {
                    #[cfg(not(target_os = "android"))]
                    let _runtime_lock =
                        java::hold_runtime(&root.with_file_name("runtimes"), &runtime.executable)?;
                    let mappings = mappings.as_ref().map(|file| root.join(&file.path));
                    control.stage(Stage::Processors, None);

                    script
                        .run(
                            root,
                            version_id,
                            &root.join(&client.path),
                            mappings.as_deref(),
                            #[cfg(target_os = "android")]
                            loader.and_then(|loader| loader.java).or(required_java),
                            #[cfg(not(target_os = "android"))]
                            &runtime,
                            control,
                        )
                        .with_context(|| format!("执行 {} 安装处理器", plan.id))?
                } else {
                    BTreeMap::new()
                };

                if has_processors {
                    control.phase_finished(Stage::Processors);
                }

                Ok(Some((plan, generated)))
            })
        },
    )?;

    // All producers, including the pack files and assets, must succeed before
    // a loader profile or integrity record can advertise a completed install.
    control.checkpoint()?;

    let launch_version = if let Some((mut plan, generated)) = prepared {
        plan.write_profile(root, generated, control)?;
        plan.id
    } else {
        version_id.to_owned()
    };

    Ok(InstalledVersion {
        required_java,
        launch_version,
    })
}

fn installation_libraries(
    profile: &mut Profile,
    platform: &Platform,
    loader: Option<(&loaders::Plan, &LoaderSelection)>,
) -> Result<Vec<FileSpec>> {
    #[cfg(target_os = "android")]
    let compatibility = launch::check_android_profile(
        profile,
        loader.map(|(plan, selection)| (plan.profile.as_slice(), selection.loader)),
    )?;
    #[cfg(not(target_os = "android"))]
    let _ = loader;
    let files = libraries(
        std::mem::take(&mut profile.libraries),
        profile.logging.take(),
        platform,
    )?;
    #[cfg(target_os = "android")]
    let files = files.into_iter().chain(compatibility).collect();

    Ok(files)
}

fn libraries(
    libraries: Vec<manifest::Library>,
    logging: Option<manifest::Logging>,
    platform: &Platform,
) -> Result<Vec<FileSpec>> {
    let mut files = BTreeMap::<PathBuf, FileSpec>::new();
    for library in &libraries {
        for artifact in library.artifacts(platform)? {
            let path = library_path(artifact.path.as_deref().context("依赖库缺少文件路径")?)?;
            let name = path.file_name().context("依赖库缺少文件名")?;
            let spec = FileSpec::artifact(
                Path::new("libraries").join(&path),
                name.to_string_lossy().into_owned(),
                artifact.clone(),
            );

            if let Some(previous) = files.get(&spec.path) {
                ensure!(
                    previous.sha1 == spec.sha1 && previous.size == spec.size,
                    "依赖库 {} 有冲突的校验值",
                    path.display()
                );
            } else {
                files.insert(spec.path.clone(), spec);
            }
        }
    }

    let mut files: Vec<_> = files.into_values().collect();
    if let Some(logging) = logging.and_then(|logging| logging.client) {
        let name = safe_name(&logging.file.id)?;
        files.push(FileSpec::artifact(
            Path::new("assets").join("log_configs").join(name),
            name.to_owned(),
            logging.file.artifact,
        ));
    }

    Ok(files)
}
