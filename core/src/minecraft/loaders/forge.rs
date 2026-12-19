use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use zip::ZipArchive;

use super::{LaunchProfile, Plan, coordinate_path, resolve_libraries};
use crate::minecraft::{
    Control, Stage, download,
    files::{self, FileDigest, FileSpec},
    java::{self, run_java},
    manifest::{Library, Platform, library_path},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Installer {
    minecraft: Option<String>,
    version: Option<String>,
    json: Option<String>,
    #[serde(default)]
    data: BTreeMap<String, SidedValue>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<Library>,
    install: Option<LegacyInstaller>,
    version_info: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyInstaller {
    minecraft: String,
    target: String,
    path: String,
    file_path: String,
}

#[derive(Deserialize)]
struct SidedValue {
    client: String,
}

#[derive(Deserialize)]
struct Processor {
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    args: Vec<String>,
    sides: Option<Vec<String>>,
    #[serde(default)]
    outputs: BTreeMap<String, String>,
}

struct Executable {
    classpath: OsString,
    main_class: String,
    minimum_java: u8,
}

pub(in crate::minecraft) struct Script {
    installer: PathBuf,
    data: BTreeMap<String, SidedValue>,
    processors: Vec<Processor>,
    inputs: HashSet<PathBuf>,
    generated: BTreeMap<PathBuf, (String, u64)>,
}

pub(super) fn prepare(
    root: &Path,
    game: &str,
    installer: PathBuf,
    repository: &str,
    platform: &Platform,
    control: &Control,
) -> Result<Plan> {
    let mut archive = ZipArchive::new(File::open(&installer)?).context("打开加载器安装包")?;
    let config: Installer =
        serde_json::from_slice(&read_entry(&mut archive, "install_profile.json")?)
            .context("解析 install_profile.json")?;
    let mut inputs = HashSet::new();
    let mut embedded_files = BTreeMap::new();

    let (profile, expected_id) = if let Some(legacy) = config.install {
        ensure!(
            legacy.minecraft == game,
            "旧版 Forge 安装包的游戏版本不匹配"
        );
        let mut version = config.version_info.context("安装包缺少 versionInfo")?;
        let attributes = version
            .as_object_mut()
            .context("无效的旧版 Forge 版本配置")?;
        attributes
            .entry("inheritsFrom")
            .or_insert_with(|| game.into());
        let library = Path::new("libraries").join(coordinate_path(&legacy.path)?);
        let embedded = slash_path(&library_path(legacy.file_path.trim_start_matches('/'))?)?;
        let digest = files::publish_if_damaged(
            &root.join(&library),
            &mut archive
                .by_name(&embedded)
                .context("安装包缺少旧版 Forge 客户端库")?,
            None,
            None,
            control,
        )?;

        embedded_files.insert(library.clone(), digest);
        inputs.insert(library);

        (serde_json::to_vec(&version)?, legacy.target)
    } else {
        ensure!(
            config.minecraft.as_deref() == Some(game),
            "安装包的游戏版本与所选版本不匹配"
        );
        let entry = config.json.as_deref().unwrap_or("version.json");
        let entry = slash_path(&library_path(entry.trim_start_matches('/'))?)?;

        (
            read_entry(&mut archive, &entry)?,
            config.version.context("安装包缺少目标版本")?,
        )
    };

    let launch = LaunchProfile::parse(&profile, game)?;

    ensure!(
        launch.id == expected_id,
        "加载器配置的版本 ID 与安装包不匹配"
    );
    let mut downloads = BTreeMap::<PathBuf, FileSpec>::new();
    let mut generated = BTreeMap::new();
    let mut legacy = BTreeMap::new();

    for (library, required) in config
        .libraries
        .iter()
        .map(|library| (library, false))
        .chain(launch.libraries.iter().map(|library| (library, true)))
    {
        control.checkpoint()?;

        if !library.supports(platform) {
            continue;
        }

        if !library.has_downloads() {
            let path = Path::new("libraries").join(coordinate_path(&library.name)?);
            if inputs.insert(path.clone()) {
                legacy.insert(path, library);
            }

            continue;
        }

        for artifact in library.artifacts(platform)? {
            let relative =
                library_path(artifact.path.as_deref().context("加载器依赖缺少文件路径")?)?;
            let path = Path::new("libraries").join(&relative);

            if inputs.contains(&path) {
                // A pending legacy coordinate has no size and cannot satisfy
                // the exact-size duplicate check below.
                ensure!(
                    !legacy.contains_key(&path),
                    "依赖 {} 的校验值冲突",
                    library.name
                );

                if let Some(previous) = downloads.get(&path) {
                    ensure!(
                        previous.sha1.eq_ignore_ascii_case(&artifact.sha1)
                            && previous.size == Some(artifact.size),
                        "依赖 {} 的校验值冲突",
                        library.name
                    );
                }

                continue;
            }

            let embedded = format!("maven/{}", slash_path(&relative)?);
            if let Ok(mut file) = archive.by_name(&embedded) {
                let target = root.join(&path);
                let digest = if files::verify(&target, &artifact.sha1, Some(artifact.size), control)
                    .is_ok()
                {
                    FileDigest {
                        sha1: artifact.sha1.clone(),
                        size: artifact.size,
                    }
                } else {
                    files::publish_if_damaged(
                        &target,
                        &mut file,
                        Some(&artifact.sha1),
                        Some(artifact.size),
                        control,
                    )?
                };

                embedded_files.insert(path.clone(), digest);
                inputs.insert(path);
            } else if !artifact.url.is_empty() {
                let spec = FileSpec::artifact(path.clone(), library.name.clone(), artifact.clone());
                downloads.insert(path.clone(), spec);
                inputs.insert(path);
            } else if required {
                generated.insert(path, (artifact.sha1.clone(), artifact.size));
            }
        }
    }

    let pending: Vec<_> = legacy.into_values().collect();
    for spec in resolve_libraries(&pending, repository, control)? {
        downloads.insert(spec.path.clone(), spec);
    }

    generated.retain(|path, _| !inputs.contains(path));
    let processors = config
        .processors
        .into_iter()
        .filter(|processor| {
            processor
                .sides
                .as_ref()
                .is_none_or(|sides| sides.iter().any(|side| side == "client"))
        })
        .collect::<Vec<_>>();
    let script = (!processors.is_empty() || !generated.is_empty()).then_some(Script {
        installer,
        data: config.data,
        processors,
        inputs,
        generated,
    });

    Ok(Plan {
        id: launch.id,
        profile,
        files: downloads.into_values().collect(),
        script: script.map(super::Script::Forge),
        embedded: embedded_files,
    })
}

fn read_entry(archive: &mut ZipArchive<File>, name: &str) -> Result<Vec<u8>> {
    const MAX_JSON: u64 = 8 * 1024 * 1024;
    let entry = archive
        .by_name(name)
        .with_context(|| format!("安装包缺少 {name}"))?;
    ensure!(entry.size() <= MAX_JSON, "安装包中的 {name} 过大");
    let mut bytes = Vec::new();
    entry.take(MAX_JSON + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_JSON, "安装包中的 {name} 过大");

    Ok(bytes)
}

fn slash_path(path: &Path) -> Result<String> {
    Ok(path
        .iter()
        .map(|part| part.to_str().context("安装包路径无效"))
        .collect::<Result<Vec<_>>>()?
        .join("/"))
}

impl Script {
    pub fn needs_mappings(&self) -> bool {
        self.processors.iter().any(Processor::downloads_mappings)
    }

    pub fn run(
        &self,
        root: &Path,
        game: &str,
        vanilla: &Path,
        mappings: Option<&Path>,
        #[cfg(target_os = "android")] required_java: Option<u8>,
        #[cfg(not(target_os = "android"))] runtime: &java::Runtime,
        control: &Control,
    ) -> Result<BTreeMap<PathBuf, FileDigest>> {
        let executables = self
            .processors
            .iter()
            .map(|processor| {
                (!processor.downloads_mappings())
                    .then(|| {
                        processor
                            .executable(root, control)
                            .with_context(|| format!("检查安装处理器 {}", processor.jar))
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>>>()?;
        let java = executables
            .iter()
            .flatten()
            .map(|tool| tool.minimum_java)
            .max()
            .map(|minimum| {
                #[cfg(target_os = "android")]
                return java::processor_java(required_java, minimum, control);
                #[cfg(not(target_os = "android"))]
                java::processor_java(&root.with_file_name("runtimes"), runtime, minimum, control)
            })
            .transpose()?;
        let install = tempfile::Builder::new().prefix("forge-").tempdir_in(root)?;
        let stage = install.path();
        let mut archive = ZipArchive::new(File::open(&self.installer)?)?;
        let base_jar = stage.join("minecraft.jar");

        download::require(control, vanilla.strip_prefix(root)?)?;
        fs::copy(vanilla, &base_jar)?;
        let libraries = stage.join("libraries");
        fs::create_dir(&libraries)?;
        let installer_jar = stage.join("installer.jar");
        fs::copy(&self.installer, &installer_jar)?;
        let mut variables = HashMap::from([
            ("SIDE".to_owned(), "client".to_owned()),
            ("MINECRAFT_JAR".to_owned(), path_arg(&base_jar)?),
            ("MINECRAFT_VERSION".to_owned(), game.to_owned()),
            ("INSTALLER".to_owned(), path_arg(&installer_jar)?),
            ("ROOT".to_owned(), path_arg(stage)?),
            ("LIBRARY_DIR".to_owned(), path_arg(&libraries)?),
        ]);
        let mut outputs = BTreeMap::new();

        for (key, value) in &self.data {
            let value = value.client.as_str();
            let value = if let Some(entry) = value.strip_prefix('/') {
                let path = library_path(entry)?;
                let name = slash_path(&path)?;
                let destination = stage.join(path);

                files::publish(
                    &destination,
                    &mut archive
                        .by_name(&name)
                        .with_context(|| format!("安装包缺少 {name}"))?,
                    None,
                    None,
                    control,
                )?;

                path_arg(&destination)?
            } else {
                self.resolve(value, &variables, root, stage, control)?
            };

            variables.insert(key.clone(), value);
        }

        for (index, (processor, executable)) in self.processors.iter().zip(executables).enumerate()
        {
            control.checkpoint()?;
            let label = format!(
                "{} / {} - {}",
                index + 1,
                self.processors.len(),
                processor.jar
            );
            control.stage(Stage::Processors, Some(label));
            let args: Vec<_> = processor
                .args
                .iter()
                .map(|arg| self.resolve(arg, &variables, root, stage, control))
                .collect::<Result<_>>()?;

            for (parameter, output) in processor.outputs.iter() {
                let path =
                    PathBuf::from(self.resolve(parameter, &variables, root, stage, control)?);
                ensure!(path.starts_with(stage), "处理器输出路径不在临时安装目录");
                let hash = self.resolve(output, &variables, root, stage, control)?;
                ensure!(files::valid_hash(&hash), "处理器输出的 SHA-1 无效");
                outputs.insert(path, hash);
            }

            let Some(executable) = executable else {
                let dest = args
                    .windows(2)
                    .find(|pair| pair[0] == "--output")
                    .map(|pair| PathBuf::from(&pair[1]))
                    .context("处理器缺少映射输出参数")?;
                ensure!(dest.starts_with(stage), "映射输出路径不在临时安装目录");
                fs::create_dir_all(dest.parent().context("无效映射路径")?)?;
                let mappings = mappings.context("原版版本资料缺少客户端映射")?;
                download::require(control, mappings.strip_prefix(root)?)?;
                fs::copy(mappings, dest)?;
                continue;
            };

            processor.run(
                java.as_deref().context("找不到 Java")?,
                &executable,
                stage,
                &args,
                control,
            )?;

            for pair in args.windows(2).filter(|pair| {
                matches!(
                    pair[0].as_str(),
                    "--output" | "--out-jar" | "--slim" | "--extra"
                )
            }) {
                let path = Path::new(&pair[1]);
                if path.is_absolute() && path.starts_with(stage) {
                    ensure!(
                        path.is_file() && path.metadata()?.len() > 0,
                        "处理器未生成 {}",
                        path.display()
                    );
                }
            }
        }

        if let Some(patched) = variables.get("PATCHED") {
            let path = Path::new(patched);
            ensure!(path.starts_with(stage), "修补产物路径不在临时安装目录");
            ZipArchive::new(File::open(path).context("处理器未生成修补后的客户端")?)
                .context("修补后的客户端归档无效")?;

            if let Some(sha1) = variables.get("PATCHED_SHA") {
                outputs.insert(path.to_path_buf(), sha1.clone());
            }
        }

        for (path, (hash, size)) in &self.generated {
            let from = stage.join(path);
            files::verify(&from, hash, Some(*size), control)?;
        }

        for (path, hash) in &outputs {
            files::verify(path, hash, None, control)?;
        }

        let mut generated = BTreeMap::new();
        import_generated(
            &libraries,
            stage,
            root,
            &self.inputs,
            control,
            &mut generated,
        )?;

        Ok(generated)
    }

    fn resolve(
        &self,
        original: &str,
        variables: &HashMap<String, String>,
        cache: &Path,
        stage: &Path,
        control: &Control,
    ) -> Result<String> {
        if let Some(literal) = original
            .strip_prefix('\'')
            .and_then(|arg| arg.strip_suffix('\''))
        {
            return Ok(literal.to_owned());
        }

        let mut value = String::new();
        let mut rest = original;

        while let Some((before, parameter)) = rest.split_once('{') {
            value.push_str(before);
            let (key, after) = parameter.split_once('}').context("未闭合的处理器变量")?;
            value.push_str(
                variables
                    .get(key)
                    .with_context(|| format!("处理器变量 {{{key}}} 未定义"))?,
            );
            rest = after;
        }

        value.push_str(rest);

        if let Some(coordinate) = value
            .strip_prefix('[')
            .and_then(|arg| arg.strip_suffix(']'))
        {
            let path = Path::new("libraries").join(coordinate_path(coordinate)?);
            let to = stage.join(&path);
            fs::create_dir_all(to.parent().context("无效处理器路径")?)?;

            if self.inputs.contains(&path) && !to.exists() {
                download::require(control, &path)?;
                fs::copy(cache.join(&path), &to)?;
            }

            return path_arg(&to);
        }

        Ok(value)
    }
}

impl Processor {
    fn downloads_mappings(&self) -> bool {
        self.args
            .windows(2)
            .any(|pair| pair[0] == "--task" && pair[1] == "DOWNLOAD_MOJMAPS")
    }

    fn executable(&self, root: &Path, control: &Control) -> Result<Executable> {
        let library = |coordinate: &str| -> Result<PathBuf> {
            let relative = Path::new("libraries").join(coordinate_path(coordinate)?);
            download::require(control, &relative)?;
            let path = root.join(relative);
            ensure!(path.is_file(), "处理器缺少依赖 {coordinate}");

            Ok(path)
        };
        let jar = library(&self.jar)?;
        let mut archive = ZipArchive::new(File::open(&jar)?)?;
        let manifest = String::from_utf8(read_entry(&mut archive, "META-INF/MANIFEST.MF")?)?;
        let entry = manifest
            .lines()
            .find_map(|line| line.strip_prefix("Main-Class: "))
            .map(str::trim)
            .context("处理器 JAR 缺少 Main-Class")?;

        ensure!(
            !entry.starts_with('-') && !entry.is_empty(),
            "处理器入口类无效"
        );
        let class_file = format!("{}.class", entry.replace('.', "/"));
        let mut header = [0u8; 8];
        archive.by_name(&class_file)?.read_exact(&mut header)?;
        ensure!(
            &header[..4] == [0xca, 0xfe, 0xba, 0xbe],
            "处理器入口类不可读取"
        );
        let major = u16::from_be_bytes([header[6], header[7]]);
        let minimum_java = u8::try_from(major.saturating_sub(44).max(8))?;
        let mut classpath = vec![jar];

        classpath.extend(
            self.classpath
                .iter()
                .map(|name| library(name))
                .collect::<Result<Vec<_>>>()?,
        );

        Ok(Executable {
            classpath: std::env::join_paths(classpath)?,
            main_class: entry.to_owned(),
            minimum_java,
        })
    }

    fn run(
        &self,
        java: &Path,
        executable: &Executable,
        stage: &Path,
        args: &[String],
        control: &Control,
    ) -> Result<()> {
        #[cfg(target_os = "android")]
        let mut command = java::processor_java_command(
            java,
            stage,
            &executable.classpath,
            &executable.main_class,
        )?;
        #[cfg(not(target_os = "android"))]
        let mut command = {
            let mut command = java::java_command(java);
            command
                .current_dir(stage)
                .args(["-Djava.awt.headless=true", "-cp"])
                .arg(&executable.classpath)
                .arg(&executable.main_class);
            command
        };
        command.args(args);
        let (status, log) = run_java(command, Duration::from_secs(300), control)
            .with_context(|| format!("运行安装处理器 {}", self.jar))?;
        ensure!(
            status.success(),
            "{} 执行失败（{}）\n{}",
            self.jar,
            status,
            log.trim()
        );

        Ok(())
    }
}

fn path_arg(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .context("安装目录路径包含无效字符")
}

fn import_generated(
    directory: &Path,
    stage: &Path,
    root: &Path,
    inputs: &HashSet<PathBuf>,
    control: &Control,
    generated: &mut BTreeMap<PathBuf, FileDigest>,
) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;

        if kind.is_dir() {
            import_generated(&entry.path(), stage, root, inputs, control, generated)?;
        } else if kind.is_file() {
            let path = entry.path();
            let relative = path.strip_prefix(stage)?;

            if !inputs.contains(relative) {
                library_path(&slash_path(relative)?)?;

                // Keep the previous write order if an output shadows a base library.
                download::require(control, relative)?;
                let digest = files::publish_if_damaged(
                    &root.join(relative),
                    &mut File::open(&path)?,
                    None,
                    None,
                    control,
                )?;
                generated.insert(relative.to_owned(), digest);
            }
        }
    }

    Ok(())
}
