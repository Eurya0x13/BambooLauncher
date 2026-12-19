use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read as _, Seek as _, Write as _},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use regex::Regex;
use serde_json::json;
use tempfile::NamedTempFile;
use zip::ZipArchive;

use super::{Loader, Plan, coordinate_path, make_plan};
use crate::minecraft::{
    Control, Stage,
    files::{self, FileDigest},
    java,
    loaders::{MOJANG_MAVEN, legacy_library},
    manifest::safe_name,
};

const SITE: &str = "https://optifine.net";
const TWEAKER: &str = "optifine.OptiFineTweaker";
const TWEAKER_CLASS: &str = "optifine/OptiFineTweaker.class";

pub(super) struct Release {
    pub(super) build: String,
    pub(super) stable: bool,
    file: String,
}

pub(super) fn releases(control: &Control, game: &str) -> Result<Vec<Release>> {
    let bytes = files::fetch_metadata(control, &format!("{SITE}/downloads"))?;
    catalog(std::str::from_utf8(&bytes)?, game)
}

static CATALOG_LINKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"adloadx\?f=((?:preview_)?OptiFine_[a-zA-Z0-9_.-]+\.jar)\b")
        .expect("static OptiFine catalog regex")
});

static DOWNLOAD_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"downloadx\?f=([a-zA-Z0-9_.-]+)&(?:amp;)?x=([0-9a-fA-F]{8,64})\b")
        .expect("static OptiFine download token regex")
});

pub(super) fn catalog(html: &str, game: &str) -> Result<Vec<Release>> {
    let prefix = format!("OptiFine_{game}_");
    let mut releases = Vec::<Release>::new();
    let mut entries = CATALOG_LINKS.captures_iter(html).peekable();

    ensure!(entries.peek().is_some(), tr!("OptiFine 官方版本目录无效"));

    for link in entries {
        let file = &link[1];
        let stable = !file.starts_with("preview_");
        let candidate = file.strip_prefix("preview_").unwrap_or(file);

        if let Some(build) = candidate
            .strip_prefix(&prefix)
            .and_then(|name| name.strip_suffix(".jar"))
            .filter(|build| safe_name(build).is_ok())
            && !releases.iter().any(|release| release.build == build)
        {
            releases.push(Release {
                build: build.into(),
                stable,
                file: file.into(),
            });
        }
    }

    releases.sort_by_key(|release| !release.stable);

    Ok(releases)
}

pub(in crate::minecraft) struct OptiFine {
    installer: NamedTempFile,
    patch: bool,
    library: PathBuf,
}

pub(super) fn prepare(root: &Path, game: &str, build: &str, control: &Control) -> Result<Plan> {
    let release = releases(control, game)?
        .into_iter()
        .find(|release| release.build == build)
        .context(tr!("所选加载器版本与 Minecraft 版本不兼容"))?;
    control.stage(Stage::Metadata, Some(release.file.clone()));
    let bytes = files::fetch_metadata(control, &format!("{SITE}/adloadx?f={}", release.file))?;
    let token = download_token(std::str::from_utf8(&bytes)?, &release.file)?;
    control.checkpoint()?;
    let installer = files::fetch_metadata(
        control,
        &format!("{SITE}/downloadx?f={}&x={token}", release.file),
    )?;
    let mut jar = ZipArchive::new(Cursor::new(&installer))?;
    ensure!(
        jar.index_for_name(TWEAKER_CLASS).is_some(),
        tr!("OptiFine 安装文件无效")
    );
    let patch = jar.index_for_name("optifine/Patcher.class").is_some();
    let name = format!("optifine:OptiFine:{game}_{build}");
    let library = Path::new("libraries").join(coordinate_path(&name)?);
    let mut libraries = vec![json!({"name": name})];
    let mut files = Vec::new();
    let mut embedded = BTreeMap::new();

    let wrapper = if let Ok(entry) = jar.by_name("launchwrapper-of.txt") {
        let mut version = String::new();
        entry.take(48).read_to_string(&mut version)?;
        let version = safe_name(version.trim())?;

        Some((
            format!("optifine:launchwrapper-of:{version}"),
            format!("launchwrapper-of-{version}.jar"),
        ))
    } else if jar.index_for_name("launchwrapper-2.0.jar").is_some() {
        Some((
            "optifine:launchwrapper:2.0".into(),
            "launchwrapper-2.0.jar".into(),
        ))
    } else {
        None
    };

    if let Some((name, entry)) = wrapper {
        let path = Path::new("libraries").join(coordinate_path(&name)?);
        let mut file = jar.by_name(&entry)?;
        let size = file.size();

        ensure!(size <= 1024 * 1024, tr!("OptiFine 安装文件无效"));
        let digest =
            files::publish_if_damaged(&root.join(&path), &mut file, None, Some(size), control)?;
        embedded.insert(path, digest);
        libraries.push(json!({"name": name}));
    } else {
        let wrapper = json!({"name": "net.minecraft:launchwrapper:1.12"});
        files.push(legacy_library(
            &serde_json::from_value(wrapper.clone())?,
            MOJANG_MAVEN,
            control,
        )?);
        libraries.push(wrapper);
    }

    let mut file = tempfile::Builder::new().suffix(".jar").tempfile_in(root)?;
    file.write_all(&installer)?;
    let mut plan = make_plan(Loader::OptiFine, game, build, TWEAKER, libraries, files)?;
    plan.script = Some(super::super::Script::OptiFine(OptiFine {
        installer: file,
        patch,
        library,
    }));
    plan.embedded = embedded;

    Ok(plan)
}

fn download_token<'a>(html: &'a str, filename: &str) -> Result<&'a str> {
    DOWNLOAD_TOKEN
        .captures_iter(html)
        .find(|capture| &capture[1] == filename)
        .and_then(|capture| capture.get(2))
        .map(|token| token.as_str())
        .context(tr!("无法从 OptiFine 官方站点获取下载地址"))
}

impl OptiFine {
    pub(in crate::minecraft::loaders) fn run(
        &self,
        root: &Path,
        vanilla: &Path,
        runtime: &java::Runtime,
        control: &Control,
    ) -> Result<BTreeMap<PathBuf, FileDigest>> {
        let stage = tempfile::tempdir_in(root)?;
        let result = stage.path().join("OptiFine.jar");

        if self.patch {
            crate::minecraft::download::require(control, vanilla.strip_prefix(root)?)?;
            let mut command = java::java_command(&runtime.executable);
            command
                .current_dir(stage.path())
                .args(["-Djava.awt.headless=true", "-cp"])
                .arg(self.installer.path())
                .arg("optifine.Patcher")
                .arg(vanilla)
                .arg(self.installer.path())
                .arg(&result);
            let (status, log) = java::run_java(command, Duration::from_secs(180), control)?;
            ensure!(
                status.success(),
                tr_format!("OptiFine 安装处理器失败：{log}", log = log.trim())
            );
        } else {
            fs::copy(self.installer.path(), &result)?;
        }

        let mut file = File::open(result)?;
        ensure!(
            ZipArchive::new(&mut file)?
                .index_for_name(TWEAKER_CLASS)
                .is_some(),
            tr!("OptiFine 安装处理器未生成可用的 JAR")
        );
        file.rewind()?;
        crate::minecraft::download::require(control, &self.library)?;
        let digest =
            files::publish_if_damaged(&root.join(&self.library), &mut file, None, None, control)?;

        Ok(BTreeMap::from([(self.library.clone(), digest)]))
    }
}
