mod stage;

use std::{
    collections::HashMap,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result, ensure};
use chrono::DateTime;
use serde_json::json;

use super::{API, Loader, Version, checked_id, files, loader_code, valid_mod_filename};
use crate::minecraft::Control;

pub(in crate::minecraft) use stage::stage_mod_updates;
pub use stage::{ModUpdateInput, ModUpdateRequest, StagedModUpdates, verify_replacement};

const CHANNELS: &[&str] = &["release", "beta", "alpha"];

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ModFingerprint {
    modified: Option<SystemTime>,
    size: u64,
    sha1: String,
}

impl ModFingerprint {
    pub fn matches(&self, metadata: &fs::Metadata) -> bool {
        metadata.is_file()
            && metadata.len() == self.size
            && metadata.modified().ok() == self.modified
    }

    pub fn sha1(&self) -> &str {
        &self.sha1
    }
}

pub type ModFingerprints = HashMap<String, ModFingerprint>;

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ModVersionCheck {
    pub current: Arc<Version>,
    pub available: Option<Arc<Version>>,
    sha1: String,
}

fn installed_file(mods: &Path, filename: &str) -> Result<PathBuf> {
    ensure!(valid_mod_filename(filename), tr!("模组文件名无效"));
    let mut found = None;
    for path in [
        mods.join(filename),
        mods.join(format!("{filename}.disabled")),
    ] {
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                ensure!(metadata.is_file() && found.is_none(), tr!("模组文件不明确"));
                found = Some(path);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    found.context(tr!("未找到已安装的模组文件"))
}

fn fingerprint(
    path: &Path,
    cached: Option<&ModFingerprint>,
    control: &Control,
) -> Result<ModFingerprint> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    let size = metadata.len();
    let modified = metadata.modified().ok();
    ensure!(metadata.is_file() && size != 0, tr!("没有可识别的模组文件"));
    if let Some(cached) = cached
        .filter(|entry| modified.is_some() && entry.modified == modified && entry.size == size)
    {
        return Ok(cached.clone());
    }
    let sha1 = files::file_sha1(&mut file, size, control)?;
    let after = file.metadata()?;
    ensure!(
        after.len() == size && after.modified().ok() == modified,
        tr!("模组文件已更改")
    );
    Ok(ModFingerprint {
        modified,
        size,
        sha1,
    })
}

fn channels(current: &Version) -> usize {
    CHANNELS
        .iter()
        .position(|&name| name == current.version_type)
        .unwrap_or(0)
        + 1
}

fn newer(
    current: &Version,
    version: &Version,
    installed_hash: &str,
    game: &str,
    loader: Loader,
) -> bool {
    if current.project_id != version.project_id
        || current.id == version.id
        || checked_id(&version.id).is_err()
        || !version.compatible(game, loader)
        || !CHANNELS[..channels(current)].contains(&version.version_type.as_str())
        || version
            .main_file()
            .is_none_or(|file| file.hashes.sha1.eq_ignore_ascii_case(installed_hash))
    {
        return false;
    }
    match (
        DateTime::parse_from_rfc3339(&current.date_published),
        DateTime::parse_from_rfc3339(&version.date_published),
    ) {
        (Ok(installed), Ok(candidate)) => candidate > installed,
        _ => false,
    }
}

pub struct ModUpdateChecker {
    mods: PathBuf,
    game: String,
    loader: Loader,
    code: &'static str,
    client: VersionClient,
}

struct VersionClient {
    agent: ureq::Agent,
    retry_at: Option<Instant>,
}

impl ModUpdateChecker {
    pub fn new(instance: &Path, game: String, loader: Loader) -> Option<Self> {
        Some(Self {
            mods: instance.join("game/mods"),
            game,
            loader,
            code: loader_code(loader)?,
            client: VersionClient::new(),
        })
    }

    pub fn check(
        &mut self,
        filename: &str,
        cached: &mut Option<ModFingerprint>,
    ) -> Result<Option<ModVersionCheck>> {
        let identity = installed_file(&self.mods, filename)
            .and_then(|path| fingerprint(&path, cached.as_ref(), &Control::default()));
        let identity = match identity {
            Ok(identity) => identity,
            Err(error) => {
                *cached = None;
                return Err(error);
            }
        };
        let sha1 = identity.sha1.clone();
        *cached = Some(identity);

        let Some(current) = self.client.identify(&sha1)? else {
            return Ok(None);
        };
        let body = serde_json::to_vec(&json!({
            "loaders": [self.code],
            "game_versions": [&self.game],
            "version_types": &CHANNELS[..channels(&current)],
        }))?;
        let available = self
            .client
            .version(
                &format!("version_file/{sha1}/update?algorithm=sha1"),
                Some(&body),
            )?
            .filter(|latest| newer(&current, latest, &sha1, &self.game, self.loader))
            .map(Arc::new);
        Ok(Some(ModVersionCheck {
            current: Arc::new(current),
            available,
            sha1,
        }))
    }
}

// Project identification only requires the installed bytes, including for disabled
// mods and instances whose loader has no supported update channel.
pub fn identify_mod_file(
    mods: &Path,
    filename: &str,
    cached: Option<&ModFingerprint>,
) -> Result<Option<Version>> {
    let path = installed_file(mods, filename)?;
    let identity = fingerprint(&path, cached, &Control::default())?;
    VersionClient::new().identify(identity.sha1())
}

impl VersionClient {
    fn new() -> Self {
        Self {
            agent: files::agent(),
            retry_at: None,
        }
    }

    fn identify(&mut self, sha1: &str) -> Result<Option<Version>> {
        let Some(current) = self.version(&format!("version_file/{sha1}?algorithm=sha1"), None)?
        else {
            return Ok(None);
        };
        checked_id(&current.project_id)?;
        checked_id(&current.id)?;
        ensure!(
            current
                .files
                .iter()
                .any(|file| file.hashes.sha1.eq_ignore_ascii_case(sha1)),
            tr!("Modrinth 返回的模组文件哈希不匹配")
        );
        Ok(Some(current))
    }

    fn version(&mut self, endpoint: &str, body: Option<&[u8]>) -> Result<Option<Version>> {
        let url = format!("{API}/{endpoint}");
        let mut can_retry = true;
        loop {
            if let Some(retry_at) = self.retry_at.take() {
                thread::sleep(retry_at.saturating_duration_since(Instant::now()));
            }
            let response = match body {
                Some(body) => self
                    .agent
                    .post(url.as_str())
                    .header("content-type", "application/json")
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .send(body),
                None => self
                    .agent
                    .get(url.as_str())
                    .config()
                    .http_status_as_error(false)
                    .build()
                    .call(),
            }
            .context(tr!("请求 Modrinth"))?;
            let code = response.status().as_u16();
            let seconds = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|header| header.to_str().ok())
                    .and_then(|value| value.parse::<u64>().ok())
            };
            if code == 429 || seconds("x-ratelimit-remaining") == Some(0) {
                let delay = seconds("retry-after")
                    .or_else(|| seconds("x-ratelimit-reset"))
                    .unwrap_or(60)
                    .clamp(1, 60);
                self.retry_at = Some(Instant::now() + Duration::from_secs(delay));
            }
            match code {
                429 if can_retry => can_retry = false,
                404 => return Ok(None),
                _ => {
                    let bytes = files::limited_bytes(response, files::METADATA_LIMIT)?;
                    return serde_json::from_slice(&bytes).context(tr!("解析 Modrinth 返回的数据"));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/modrinth/updates.rs"]
mod tests;
