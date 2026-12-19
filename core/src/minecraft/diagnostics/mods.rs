use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Seek},
    path::Path,
};

use serde_json::Value;
use zip::ZipArchive;

use super::versions;
use crate::minecraft::Loader;

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    Duplicate,
    Version,
    Conflict,
    Loader,
    ServerOnly,
    Unreadable,
    Unknown,
    Unverified,
}
impl Problem {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Missing => tr!("未找到前置模组"),
            Self::Duplicate => tr!("模组 ID 重复"),
            Self::Version => tr!("依赖版本不匹配"),
            Self::Conflict => tr!("模组声明冲突"),
            Self::Loader => tr!("加载器不匹配"),
            Self::ServerOnly => tr!("仅供服务端使用"),
            Self::Unreadable => tr!("无法读取模组文件"),
            Self::Unknown => tr!("无法识别模组元数据"),
            Self::Unverified => tr!("依赖条件需人工核对"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairTarget {
    pub(crate) requester: String,
    pub(crate) dependency: String,
    pub(crate) ranges: Vec<String>,
    pub(crate) replace: Option<String>,
}

impl RepairTarget {
    pub(crate) fn accepts(&self, version: &str) -> Option<bool> {
        versions::any(
            self.ranges
                .iter()
                .map(|req| versions::matches(version, req)),
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Finding {
    pub file: String,
    pub problem: Problem,
    pub detail: String,
    pub repair: Option<RepairTarget>,
}

#[derive(Default, Debug)]
pub struct Audit {
    pub checked: usize,
    pub findings: Vec<Finding>,
}

struct Dependency {
    id: String,
    ranges: Vec<String>,
    incompatible: bool,
}

#[derive(Default)]
pub(super) struct Metadata {
    ids: Vec<(String, String)>,
    pub(super) aliases: Vec<(String, String)>,
    dependencies: Vec<Dependency>,
    nested: Vec<String>,
    server_only: bool,
    partial: bool,
}

fn ranges(value: &Value) -> Option<Vec<String>> {
    if let Some(range) = value.as_str() {
        return Some(vec![range.to_owned()]);
    }

    let all = value.get("all").is_some();
    let items = value
        .get("all")
        .or_else(|| value.get("any"))
        .unwrap_or(value);
    let ranges = items
        .as_array()?
        .iter()
        .map(|range| range.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .filter(|v| !v.is_empty())?;

    Some(if all { vec![ranges.join(" ")] } else { ranges })
}

fn json_mod(data: &[u8], quilt: bool) -> Option<Metadata> {
    let root: Value = serde_json::from_slice(data).ok()?;
    let m = if quilt { &root["quilt_loader"] } else { &root };

    let id = m["id"].as_str()?;
    let version = m["version"].as_str().unwrap_or_default();
    let mut result = Metadata {
        ids: vec![(id.into(), version.into())],
        server_only: root["environment"] == "server"
            || root["minecraft"]["environment"] == "dedicated_server",
        ..Metadata::default()
    };

    for alias in m["provides"].as_array().into_iter().flatten() {
        if let Some(name) = alias.as_str().or_else(|| alias["id"].as_str()) {
            result.aliases.push((
                name.into(),
                alias["version"].as_str().unwrap_or(version).into(),
            ));
        }
    }

    for jar in m["jars"].as_array().into_iter().flatten() {
        if let Some(path) = jar.as_str().or_else(|| jar["file"].as_str()) {
            result.nested.push(path.into());
        }
    }

    for key in ["depends", "breaks"] {
        let incompatible = key == "breaks";
        let Some(deps) = m.get(key) else { continue };
        if let Some(map) = deps.as_object() {
            for (id, value) in map {
                if let Some(ranges) = ranges(value) {
                    result.dependencies.push(Dependency {
                        id: id.clone(),
                        ranges,
                        incompatible,
                    });
                } else {
                    result.partial = true;
                }
            }
        } else if let Some(array) = deps.as_array() {
            for item in array {
                if item["optional"] == true {
                    continue;
                }

                let name = item.as_str().or_else(|| item["id"].as_str());
                let req = item
                    .get("versions")
                    .map_or_else(|| Some(vec!["*".into()]), ranges);

                if let (Some(id), Some(ranges), None) = (name, req, item.get("unless")) {
                    result.dependencies.push(Dependency {
                        id: id.into(),
                        ranges,
                        incompatible,
                    });
                } else {
                    result.partial = true;
                }
            }
        } else {
            result.partial = true;
        }
    }

    Some(result)
}

fn forge_mod(data: &[u8], manifest: Option<Vec<u8>>) -> Option<Metadata> {
    let root: toml::Table = toml::from_str(std::str::from_utf8(data).ok()?).ok()?;
    let manifest_version = manifest
        .as_deref()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|s| {
            s.lines()
                .find_map(|line| line.strip_prefix("Implementation-Version: "))
        });
    let mut result = Metadata::default();

    for m in root.get("mods")?.as_array()? {
        let id = m.get("modId")?.as_str()?;
        let version = match m.get("version").and_then(toml::Value::as_str) {
            Some("${file.jarVersion}") => manifest_version.unwrap_or_default(),
            other => other.unwrap_or_default(),
        };
        result.ids.push((id.into(), version.into()));

        let Some(deps) = root
            .get("dependencies")
            .and_then(|t| t.get(id))
            .and_then(toml::Value::as_array)
        else {
            continue;
        };

        for dep in deps {
            let field = |name: &str| dep.get(name).and_then(toml::Value::as_str);
            if field("side") == Some("SERVER")
                || dep.get("mandatory").and_then(toml::Value::as_bool) == Some(false)
                || matches!(field("type"), Some("optional" | "discouraged"))
            {
                continue;
            }

            let range = field("versionRange").unwrap_or("*").trim();
            result.dependencies.push(Dependency {
                id: field("modId")?.into(),
                ranges: vec![if range.starts_with(['[', '(']) {
                    range.into()
                } else {
                    "*".into()
                }],
                incompatible: field("type") == Some("incompatible"),
            });
        }
    }

    (!result.ids.is_empty()).then_some(result)
}

fn read<R: Read + Seek>(jar: &mut ZipArchive<R>, path: &str, limit: u64) -> Option<Vec<u8>> {
    let file = jar.by_name(path).ok()?;
    if !file.is_file() || file.size() > limit {
        return None;
    }

    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;

    (bytes.len() as u64 <= limit).then_some(bytes)
}

const FABRIC: &str = "fabric.mod.json";
const QUILT: &str = "quilt.mod.json";
const FORGE: &str = "META-INF/mods.toml";
const NEO: &str = "META-INF/neoforge.mods.toml";
const META_LIMIT: u64 = 512 * 1024;

fn metadata<R: Read + Seek>(jar: &mut ZipArchive<R>, loader: Loader) -> Result<Metadata, Problem> {
    let supported: &[&str] = match loader {
        Loader::Fabric => &[FABRIC],
        Loader::Quilt => &[QUILT, FABRIC],
        Loader::Forge => &[FORGE],
        Loader::NeoForge => &[NEO, FORGE],
        _ => &[],
    };

    let Some(&name) = supported
        .iter()
        .find(|name| jar.index_for_name(name).is_some())
    else {
        return Err(
            if [FABRIC, QUILT, FORGE, NEO]
                .iter()
                .any(|name| jar.index_for_name(name).is_some())
            {
                Problem::Loader
            } else {
                Problem::Unknown
            },
        );
    };

    let data = read(jar, name, META_LIMIT).ok_or(Problem::Unreadable)?;

    if matches!(name, FABRIC | QUILT) {
        return json_mod(&data, name == QUILT).ok_or(Problem::Unknown);
    }

    let mut m =
        forge_mod(&data, read(jar, "META-INF/MANIFEST.MF", META_LIMIT)).ok_or(Problem::Unknown)?;
    let jarjar = "META-INF/jarjar/metadata.json";

    if jar.index_for_name(jarjar).is_some() {
        let raw = read(jar, jarjar, META_LIMIT).ok_or(Problem::Unknown)?;
        let nested: Value = serde_json::from_slice(&raw).map_err(|_| Problem::Unknown)?;

        for item in nested["jars"].as_array().into_iter().flatten() {
            if let Some(path) = item["path"].as_str() {
                m.nested.push(path.into());
            }
        }
    }

    Ok(m)
}

// Bundled providers satisfy requirements, but loaders choose among nested copies.
// Only top-level installed files count as duplicates.
fn bundled<R: Read + Seek>(
    jar: &mut ZipArchive<R>,
    loader: Loader,
    m: &mut Metadata,
    budget: &mut u64,
    depth: usize,
) {
    for path in std::mem::take(&mut m.nested) {
        if depth >= 4 || *budget == 0 {
            m.partial = true;
            break;
        }

        let Some(bytes) = read(jar, &path, *budget) else {
            m.partial = true;
            continue;
        };

        *budget -= bytes.len() as u64;

        let Ok(mut inner) = ZipArchive::new(Cursor::new(bytes)) else {
            m.partial = true;
            continue;
        };

        match metadata(&mut inner, loader) {
            Ok(mut child) if !child.server_only => {
                bundled(&mut inner, loader, &mut child, budget, depth + 1);
                m.partial |= child.partial;
                m.aliases.extend(child.ids);
                m.aliases.extend(child.aliases);
            }
            Err(Problem::Unreadable) => m.partial = true,
            _ => {}
        }
    }
}

fn inspect(path: &Path, loader: Loader) -> Result<Metadata, Problem> {
    let file = File::open(path).map_err(|_| Problem::Unreadable)?;
    let mut jar = ZipArchive::new(BufReader::new(file)).map_err(|_| Problem::Unreadable)?;
    let mut m = metadata(&mut jar, loader)?;

    if m.server_only {
        return Err(Problem::ServerOnly);
    }

    let mut budget = 32 * 1024 * 1024;
    bundled(&mut jar, loader, &mut m, &mut budget, 0);

    Ok(m)
}

pub(super) fn loader_metadata(
    root: &Path,
    loader: Loader,
    build: Option<&str>,
) -> Option<Metadata> {
    let (group, artifact) = match loader {
        Loader::Fabric => ("net/fabricmc", "fabric-loader"),
        Loader::Quilt => ("org/quiltmc", "quilt-loader"),
        _ => return None,
    };
    let build = crate::minecraft::manifest::safe_name(build?).ok()?;
    let file = root
        .join("minecraft/libraries")
        .join(group)
        .join(artifact)
        .join(build)
        .join(format!("{artifact}-{build}.jar"));

    inspect(&file, loader).ok()
}

pub fn audit(
    directory: &Path,
    loader: Loader,
    minecraft: &str,
    build: Option<&str>,
) -> io::Result<Audit> {
    scan(directory, loader, minecraft, build, None)
}

struct Overlay<'a> {
    omit: Option<&'a str>,
    staged: &'a Path,
    names: &'a [String],
}

fn scan(
    directory: &Path,
    loader: Loader,
    minecraft: &str,
    build: Option<&str>,
    overlay: Option<Overlay<'_>>,
) -> io::Result<Audit> {
    let mut audit = Audit::default();
    let mut mods = BTreeMap::new();
    let entries = match fs::read_dir(directory) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(audit),
        other => other?,
    };

    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();

        if overlay.as_ref().and_then(|o| o.omit) == Some(file.as_str())
            || file.starts_with('.')
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("jar"))
            || entry.file_type()?.is_dir()
        {
            continue;
        }

        audit.checked += 1;

        let meta = if entry.file_type()?.is_file() {
            inspect(&path, loader)
        } else {
            Err(Problem::Unreadable)
        };

        match meta {
            Ok(m) => {
                mods.insert(file, m);
            }
            Err(problem) => audit.findings.push(Finding {
                file,
                detail: if problem == Problem::Loader {
                    loader.label().into()
                } else {
                    String::new()
                },
                problem,
                repair: None,
            }),
        }
    }

    if let Some(overlay) = overlay {
        for name in overlay.names {
            let m = inspect(&overlay.staged.join(name), loader)
                .map_err(|p| io::Error::other(p.label()))?;

            if mods.insert(name.clone(), m).is_some() {
                return Err(io::Error::other(tr!("模组文件名重复")));
            }

            audit.checked += 1;
        }
    }

    let bundled_loader = crate::minecraft::data_dir()
        .ok()
        .and_then(|root| loader_metadata(&root, loader, build));
    let mut providers: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
    let mut primary = BTreeMap::<&str, Vec<&str>>::new();

    providers.insert("minecraft", vec![("Minecraft", minecraft)]);
    let platform = match loader {
        Loader::Fabric => "fabricloader",
        Loader::Quilt => "quilt_loader",
        Loader::Forge => "forge",
        Loader::NeoForge => "neoforge",
        _ => "",
    };
    providers.insert(platform, vec![(loader.label(), build.unwrap_or_default())]);

    if let Some(loader_mod) = &bundled_loader {
        for (id, version) in &loader_mod.aliases {
            providers
                .entry(id)
                .or_default()
                .push((loader.label(), version));
        }
    }

    for (file, m) in &mods {
        for (id, version) in m.ids.iter().chain(&m.aliases) {
            providers.entry(id).or_default().push((file, version));
        }

        for (id, _) in &m.ids {
            primary.entry(id).or_default().push(file);
        }
    }

    for (&id, files) in &primary {
        if files.len() > 1 {
            audit.findings.push(Finding {
                file: files.join(", "),
                problem: Problem::Duplicate,
                repair: None,
                detail: id.into(),
            });
        }
    }

    for (file, m) in &mods {
        if m.partial {
            audit.findings.push(Finding {
                file: file.clone(),
                problem: Problem::Unverified,
                repair: None,
                detail: String::new(),
            });
        }

        for dep in &m.dependencies {
            if dep.id == "java" || (loader == Loader::Quilt && dep.id == "fabricloader") {
                continue;
            }

            let candidates = providers.get(dep.id.as_str());
            let problem = match candidates {
                None if dep.incompatible => continue,
                None => Problem::Missing,
                Some(items) => {
                    let ok = versions::any(items.iter().flat_map(|(_, version)| {
                        dep.ranges
                            .iter()
                            .map(move |req| versions::matches(version, req))
                    }));

                    match ok {
                        None => Problem::Unverified,
                        Some(true) if dep.incompatible => Problem::Conflict,
                        Some(false) if !dep.incompatible => Problem::Version,
                        _ => continue,
                    }
                }
            };
            let mut detail = format!("{} {}", dep.id, dep.ranges.join(" | "));

            if let Some(items) = candidates {
                for (name, version) in items.iter().take(4) {
                    detail.push_str(&format!(" - {name} {version}"));
                }
            }

            let target = |replace| RepairTarget {
                requester: file.clone(),
                dependency: dep.id.clone(),
                ranges: dep.ranges.clone(),
                replace,
            };
            let repair = match problem {
                Problem::Missing => Some(target(None)),
                Problem::Version if dep.id == "minecraft" || dep.id == platform => {
                    Some(target(Some(file.clone())))
                }
                Problem::Version => match primary.get(dep.id.as_str()).map(Vec::as_slice) {
                    Some([provider]) if *provider != file => Some(target(Some((*provider).into()))),
                    _ => None,
                },
                _ => None,
            };
            audit.findings.push(Finding {
                file: file.clone(),
                repair,
                problem,
                detail,
            });
        }
    }

    audit.findings.sort_by(|a, b| a.file.cmp(&b.file));

    Ok(audit)
}

/// Assess only the reviewed files, never arbitrary extra files in the staging directory.
pub(in crate::minecraft) fn verify_repair(
    directory: &Path,
    loader: Loader,
    minecraft: &str,
    build: Option<&str>,
    target: &RepairTarget,
    staged: &Path,
    names: &[String],
) -> anyhow::Result<()> {
    use anyhow::ensure;
    let before = audit(directory, loader, minecraft, build)?;
    ensure!(
        before
            .findings
            .iter()
            .any(|item| item.repair.as_ref() == Some(target)),
        tr!("依赖检查结果已变化，请重新检查")
    );
    let root = names
        .first()
        .ok_or_else(|| anyhow::anyhow!(tr!("没有已校验的模组更新")))?;
    let candidate = inspect(&staged.join(root), loader).map_err(|p| anyhow::anyhow!(p.label()))?;

    if let Some(old) = &target.replace {
        let original =
            inspect(&directory.join(old), loader).map_err(|p| anyhow::anyhow!(p.label()))?;
        ensure!(
            original
                .ids
                .iter()
                .all(|(id, _)| candidate.ids.iter().any(|(new, _)| new == id)),
            tr!("候选文件的模组 ID 不匹配")
        );
    }

    if target.replace.as_ref() != Some(&target.requester) {
        ensure!(
            candidate
                .ids
                .iter()
                .chain(&candidate.aliases)
                .any(|(id, v)| id == &target.dependency && target.accepts(v) == Some(true)),
            tr!("候选文件未提供所需的模组或版本")
        );
    }

    let after = scan(
        directory,
        loader,
        minecraft,
        build,
        Some(Overlay {
            omit: target.replace.as_deref(),
            staged,
            names,
        }),
    )?;

    for issue in after.findings {
        ensure!(
            issue.repair.as_ref() != Some(target) && before.findings.contains(&issue),
            "{} - {} - {}",
            issue.file,
            issue.problem.label(),
            issue.detail
        );
    }

    Ok(())
}
