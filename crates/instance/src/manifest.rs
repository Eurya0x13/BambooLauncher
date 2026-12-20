use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{LazyLock, Mutex},
};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Manifest {
    pub versions: Vec<Version>,
}

#[derive(Clone, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub release_time: String,
    pub url: String,
    pub sha1: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub downloads: ClientDownloads,
    pub asset_index: NamedArtifact,
    pub libraries: Vec<Library>,
    pub java_version: Option<JavaVersion>,
    pub logging: Option<Logging>,
}

#[derive(Deserialize)]
pub struct ClientDownloads {
    pub client: Artifact,
    pub client_mappings: Option<Artifact>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    pub major_version: u8,
}

#[derive(Deserialize)]
pub struct Logging {
    pub client: Option<ClientLogging>,
}

#[derive(Deserialize)]
pub struct ClientLogging {
    pub file: NamedArtifact,
    #[serde(default)]
    pub argument: String,
}

#[derive(Deserialize)]
pub struct NamedArtifact {
    pub id: String,
    #[serde(flatten)]
    pub artifact: Artifact,
}

#[derive(Deserialize)]
pub struct AssetIndex {
    pub objects: BTreeMap<String, Asset>,
    #[serde(default, rename = "virtual")]
    pub virtual_assets: bool,
    #[serde(default)]
    pub map_to_resources: bool,
}

#[derive(Deserialize)]
pub struct Asset {
    pub hash: String,
    pub size: u64,
}

#[derive(Clone, Deserialize)]
pub struct Artifact {
    pub url: String,
    pub sha1: String,
    pub size: u64,
    pub path: Option<String>,
}

#[derive(Deserialize)]
pub struct Library {
    pub name: String,
    pub url: Option<String>,
    #[serde(default)]
    pub checksums: Vec<String>,
    downloads: Option<LibraryDownloads>,
    #[serde(default)]
    natives: HashMap<String, String>,
    #[serde(default)]
    rules: Vec<Rule>,
    #[cfg(not(target_os = "android"))]
    extract: Option<NativeExtraction>,
}

#[cfg(not(target_os = "android"))]
#[derive(Deserialize)]
struct NativeExtraction {
    #[serde(default)]
    exclude: Vec<String>,
}

#[derive(Deserialize)]
struct LibraryDownloads {
    artifact: Option<Artifact>,
    #[serde(default)]
    classifiers: HashMap<String, Artifact>,
}

#[derive(Deserialize)]
pub struct Rule {
    action: RuleAction,
    os: Option<RuleOs>,
    #[serde(default)]
    features: HashMap<String, bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RuleAction {
    Allow,
    Disallow,
}

#[derive(Deserialize)]
struct RuleOs {
    name: Option<String>,
    arch: Option<String>,
    version: Option<String>,
}

pub struct Platform {
    os: &'static str,
    arch: &'static str,
    java_arch: &'static str,
    bits: &'static str,
}

impl Platform {
    pub fn android_arm64() -> Self {
        Self {
            os: "android",
            arch: "aarch64",
            java_arch: "aarch64",
            bits: "64",
        }
    }

    pub fn current() -> Result<Self> {
        let os = match std::env::consts::OS {
            "android" => "android",
            "linux" => "linux",
            "windows" => "windows",
            "macos" => "osx",
            platform => anyhow::bail!("当前平台暂不支持原版下载（{platform}）"),
        };
        let arch = std::env::consts::ARCH;
        let java_arch = match arch {
            "x86_64" => "amd64",
            "aarch64" if os == "windows" => "arm64",
            other => other,
        };
        let bits = if usize::BITS == 64 { "64" } else { "32" };

        Ok(Self {
            os,
            arch,
            java_arch,
            bits,
        })
    }
}

impl Library {
    pub fn supports(&self, platform: &Platform) -> bool {
        let mut allowed = self.rules.is_empty();
        for rule in &self.rules {
            if rule.features.values().any(|enabled| *enabled) {
                continue;
            }

            if let Some(os) = &rule.os {
                if os.name.as_deref().is_some_and(|name| name != platform.os)
                    || os
                        .arch
                        .as_deref()
                        .is_some_and(|arch| arch != platform.arch && arch != platform.java_arch)
                {
                    continue;
                }

                // Cache both OS-version variants. Launch-time rules choose between them.
                if os.version.is_some() {
                    allowed |= matches!(rule.action, RuleAction::Allow);
                    continue;
                }
            }

            allowed = matches!(rule.action, RuleAction::Allow);
        }

        allowed
    }

    pub fn has_downloads(&self) -> bool {
        self.downloads.is_some()
    }

    pub fn artifacts<'a>(&'a self, platform: &Platform) -> Result<Vec<&'a Artifact>> {
        let Some(downloads) = self.downloads.as_ref().filter(|_| self.supports(platform)) else {
            return Ok(Vec::new());
        };

        let mut artifacts: Vec<_> = downloads.artifact.iter().collect();

        if let Some(classifier) = self.natives.get(platform.os) {
            let classifier = classifier.replace("${arch}", platform.bits);
            artifacts.push(
                downloads
                    .classifiers
                    .get(&classifier)
                    .with_context(|| format!("{} 缺少本机依赖 {classifier}", self.name))?,
            );
        }

        Ok(artifacts)
    }

    pub fn launch_files(
        &self,
        platform: &Platform,
        os_version: &str,
    ) -> Result<Option<(Option<&Artifact>, Option<&Artifact>)>> {
        if !Rule::allows(&self.rules, platform, os_version)? {
            return Ok(None);
        }

        let Some(downloads) = &self.downloads else {
            return Ok(Some((None, None)));
        };

        let native = self
            .natives
            .get(platform.os)
            .map(|classifier| {
                let classifier = classifier.replace("${arch}", platform.bits);

                downloads
                    .classifiers
                    .get(&classifier)
                    .with_context(|| format!("{} 缺少本机依赖 {classifier}", self.name))
            })
            .transpose()?;
        Ok(Some((downloads.artifact.as_ref(), native)))
    }

    #[cfg(not(target_os = "android"))]
    pub fn extraction_excludes(&self) -> &[String] {
        self.extract
            .as_ref()
            .map_or(&[], |extract| &extract.exclude)
    }
}

impl Rule {
    pub fn allows(rules: &[Self], platform: &Platform, os_version: &str) -> Result<bool> {
        Self::allows_features(rules, platform, os_version, &[])
    }

    pub fn allows_features(
        rules: &[Self],
        platform: &Platform,
        os_version: &str,
        enabled: &[&str],
    ) -> Result<bool> {
        let mut allowed = rules.is_empty();
        for rule in rules {
            if rule
                .features
                .iter()
                .any(|(name, &required)| enabled.contains(&name.as_str()) != required)
            {
                continue;
            }

            if let Some(os) = &rule.os {
                if os.name.as_deref().is_some_and(|name| name != platform.os)
                    || os
                        .arch
                        .as_deref()
                        .is_some_and(|arch| arch != platform.arch && arch != platform.java_arch)
                {
                    continue;
                }

                if let Some(version) = &os.version
                    && !matches_os_version(version, os_version)?
                {
                    continue;
                }
            }

            allowed = matches!(rule.action, RuleAction::Allow);
        }

        Ok(allowed)
    }
}

static OS_VERSION_REGEXES: LazyLock<Mutex<HashMap<String, regex::Regex>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn matches_os_version(pattern: &str, os_version: &str) -> Result<bool> {
    {
        let cache = OS_VERSION_REGEXES
            .lock()
            .unwrap_or_else(|error| error.into_inner());

        if let Some(regex) = cache.get(pattern) {
            return Ok(regex.is_match(os_version));
        }
    }
    let regex = regex::RegexBuilder::new(pattern)
        .size_limit(1 << 20)
        .build()
        .context("无法解析版本清单的系统规则")?;
    let matched = regex.is_match(os_version);
    let mut cache = OS_VERSION_REGEXES
        .lock()
        .unwrap_or_else(|error| error.into_inner());

    if cache.len() < 64 {
        cache.insert(pattern.to_owned(), regex);
    }

    Ok(matched)
}

pub fn safe_name(name: &str) -> Result<&str> {
    ensure!(
        !name.is_empty()
            && !name.ends_with(['.', ' '])
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-+ ".contains(&c)),
        "官方目录包含无效的文件名 {name:?}"
    );
    Ok(name)
}

pub fn library_path(path: &str) -> Result<PathBuf> {
    path.split('/').map(safe_name).collect()
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/manifest.rs"]
mod tests;

pub fn java_requirement(profile: &Profile) -> Option<u8> {
    profile
        .java_version
        .as_ref()
        .map(|java| java.major_version)
        .or_else(|| (!cfg!(target_os = "android")).then_some(8))
}
