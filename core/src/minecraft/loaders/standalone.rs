mod optifine;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use md5::{Digest as _, Md5};
use serde::Deserialize;
use serde_json::{Value, json};
use zip::ZipArchive;

use super::{Loader, LoaderBuild, Plan, coordinate_path, legacy_library};
use crate::minecraft::{
    Control, Stage,
    files::{self, FileSpec},
    manifest::{Library, Platform, safe_name},
};

pub(super) use optifine::OptiFine;

const CENTRAL: &str = "https://repo.maven.apache.org/maven2/";
const LITE_RELEASE: &str = "https://dl.liteloader.com/versions";
const LITE_SNAPSHOT: &str = "https://repo.mumfrey.com/content/repositories/snapshots";
const LITE_TWEAKER: &str = "com.mumfrey.liteloader.launch.LiteLoaderTweaker";

pub(super) fn builds(agent: &ureq::Agent, loader: Loader, game: &str) -> Result<Vec<LoaderBuild>> {
    match loader {
        Loader::OptiFine => Ok(optifine::releases(agent, game)?
            .into_iter()
            .map(|release| LoaderBuild {
                version: release.build,
                stable: release.stable,
                recommended: false,
            })
            .collect()),
        Loader::LiteLoader => Ok(lite_releases(agent, game)?
            .into_iter()
            .map(|release| LoaderBuild {
                version: release.version,
                stable: !release.snapshot,
                recommended: false,
            })
            .collect()),
        _ => unreachable!("only standalone loaders use this catalog"),
    }
}

pub(super) fn prepare(
    agent: &ureq::Agent,
    root: &Path,
    game: &str,
    loader: Loader,
    build: &str,
    platform: &Platform,
    control: &Control,
) -> Result<Plan> {
    if loader == Loader::OptiFine {
        return optifine::prepare(agent, root, game, build, control);
    }
    let release = lite_releases(agent, game)?
        .into_iter()
        .find(|release| release.version == build)
        .context(tr!("所选加载器版本与 Minecraft 版本不兼容"))?;
    let url = lite_url(agent, game, &release)?;
    let name = format!("com.mumfrey:liteloader:{build}");
    let path = Path::new("libraries").join(coordinate_path(&name)?);
    control.stage(Stage::Metadata, Some(release.file.clone()));
    let bytes = files::fetch_metadata(agent, &url)?;
    let listed_md5_matches =
        format!("{:x}", Md5::digest(&bytes)).eq_ignore_ascii_case(&release.md5);
    let sha1 = if release.snapshot && !listed_md5_matches {
        // The old catalog can lag behind the timestamped releases in the upstream repository.
        let spec = FileSpec::for_maven(agent, path.clone(), url.clone(), control)
            .context(tr!("LiteLoader 文件校验失败"))?;
        Some(spec.sha1)
    } else {
        ensure!(listed_md5_matches, tr!("LiteLoader 文件校验失败"));
        None
    };
    let jar = ZipArchive::new(Cursor::new(&bytes))?;
    ensure!(
        jar.index_for_name("com/mumfrey/liteloader/launch/LiteLoaderTweaker.class")
            .is_some(),
        tr!("LiteLoader 安装文件无效")
    );
    let digest = files::publish_if_damaged(
        &root.join(&path),
        &mut bytes.as_slice(),
        sha1.as_deref(),
        Some(bytes.len() as u64),
        control,
    )
    .context(tr!("LiteLoader 文件校验失败"))?;
    let mut libraries = vec![json!({"name": name})];
    let mut files = vec![FileSpec::new(
        path,
        release.file,
        url,
        digest.sha1,
        Some(digest.size),
    )];
    for entry in release.libraries {
        let library: Library = serde_json::from_value(entry.clone())?;
        if library.supports(platform) {
            files.push(legacy_library(agent, &library, CENTRAL, control)?);
            libraries.push(entry);
        }
    }
    make_plan(loader, game, build, LITE_TWEAKER, libraries, files)
}

fn make_plan(
    loader: Loader,
    game: &str,
    build: &str,
    tweaker: &str,
    libraries: Vec<Value>,
    files: Vec<FileSpec>,
) -> Result<Plan> {
    let id = format!("{game}-{}-{build}", loader.source_label());
    let profile = serde_json::to_vec(&json!({
        "id": id,
        "inheritsFrom": game,
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "libraries": libraries,
        "arguments": { "game": ["--tweakClass", tweaker], "jvm": [] },
    }))?;
    Ok(Plan {
        id,
        profile,
        files,
        script: None,
        embedded: BTreeMap::new(),
    })
}

#[derive(Deserialize)]
struct LiteIndex {
    versions: HashMap<String, LiteVersion>,
}

#[derive(Deserialize)]
struct LiteVersion {
    artefacts: Option<LiteBranch>,
    snapshots: Option<LiteBranch>,
}

#[derive(Deserialize)]
struct LiteBranch {
    #[serde(rename = "com.mumfrey:liteloader")]
    builds: BTreeMap<String, LiteRelease>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiteRelease {
    version: String,
    file: String,
    md5: String,
    tweak_class: String,
    libraries: Vec<Value>,
    #[serde(skip)]
    snapshot: bool,
}

fn lite_game(game: &str) -> bool {
    let mut parts = game.split('.');
    parts.next() == Some("1")
        && parts
            .next()
            .and_then(|minor| minor.parse::<u8>().ok())
            .is_some_and(|minor| (6..=12).contains(&minor))
        && parts.next().is_none_or(|patch| patch.parse::<u8>().is_ok())
        && parts.next().is_none()
}

fn lite_releases(agent: &ureq::Agent, game: &str) -> Result<Vec<LiteRelease>> {
    if !lite_game(game) {
        return Ok(Vec::new());
    }
    let bytes = files::fetch_metadata(agent, &format!("{LITE_RELEASE}/versions.json"))?;
    parse_lite_releases(&bytes, game)
}

fn parse_lite_releases(bytes: &[u8], game: &str) -> Result<Vec<LiteRelease>> {
    let mut index: LiteIndex = serde_json::from_slice(bytes)?;
    let mut releases = Vec::new();
    let Some(version) = index.versions.remove(game) else {
        return Ok(releases);
    };
    let mut seen = HashSet::new();
    for (branch, snapshot) in [(version.artefacts, false), (version.snapshots, true)] {
        let Some(mut branch) = branch else { continue };
        // Only the latest published snapshot is served by the upstream Maven metadata.
        let latest = branch.builds.remove("latest");
        let previous = branch.builds.into_values().filter(|_| !snapshot);
        for mut release in latest.into_iter().chain(previous) {
            if release.tweak_class == LITE_TWEAKER
                && safe_name(&release.version).is_ok()
                && safe_name(&release.file).is_ok()
                && release.file.starts_with("liteloader-")
                && release.file.ends_with(".jar")
                && release.md5.len() == 32
                && release.md5.bytes().all(|byte| byte.is_ascii_hexdigit())
                && seen.insert(release.version.clone())
            {
                release.snapshot = snapshot;
                releases.push(release);
            }
        }
    }
    Ok(releases)
}

fn lite_url(agent: &ureq::Agent, game: &str, release: &LiteRelease) -> Result<String> {
    if !release.snapshot {
        return Ok(format!(
            "{LITE_RELEASE}/com/mumfrey/liteloader/{game}/{}",
            release.file
        ));
    }
    let parent = format!("{LITE_SNAPSHOT}/com/mumfrey/liteloader/{game}-SNAPSHOT");
    let bytes = files::fetch_metadata(agent, &format!("{parent}/maven-metadata.xml"))?;
    let metadata = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
    let snapshot = metadata
        .descendants()
        .find(|node| node.has_tag_name("snapshot"))
        .context(tr!("LiteLoader 快照资料无效"))?;
    let field = |name| {
        snapshot
            .children()
            .find(|node| node.has_tag_name(name))
            .and_then(|node| node.text())
            .filter(|value| {
                !value.is_empty()
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b'.')
            })
            .context(tr!("LiteLoader 快照资料无效"))
    };
    let timestamp = field("timestamp")?;
    let build = field("buildNumber")?;
    Ok(format!(
        "{parent}/liteloader-{game}-{timestamp}-{build}-release.jar"
    ))
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/standalone_loaders.rs"]
mod tests;
