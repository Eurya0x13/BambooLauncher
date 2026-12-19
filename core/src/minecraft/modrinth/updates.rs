mod stage;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result, ensure};
use chrono::DateTime;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::{API, Loader, Version, checked_id, files, loader_code, valid_mod_filename};
use crate::minecraft::{Control, transfer};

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

pub(super) fn fingerprint(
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
    control: Control,
    cooldown: Option<(Instant, Duration)>,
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

    pub fn check_batch(
        &mut self,
        items: &[(String, Option<ModFingerprint>)],
    ) -> Vec<(
        String,
        Option<ModFingerprint>,
        Result<Option<ModVersionCheck>>,
    )> {
        if items.is_empty() {
            return Vec::new();
        }

        let workers = thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .clamp(1, 6)
            .min(items.len());
        let next = AtomicUsize::new(0);
        let mut fingerprinted: Vec<Option<(Option<ModFingerprint>, Result<String>)>> =
            (0..items.len()).map(|_| None).collect();

        if workers == 1 {
            for (slot, (filename, cached)) in fingerprinted.iter_mut().zip(items) {
                let result = installed_file(&self.mods, filename)
                    .and_then(|path| fingerprint(&path, cached.as_ref(), &Control::default()));
                *slot = Some(match result {
                    Ok(identity) => {
                        let sha1 = identity.sha1.clone();
                        (Some(identity), Ok(sha1))
                    }
                    Err(error) => (None, Err(error)),
                });
            }
        } else {
            let results: Vec<Vec<(usize, Option<ModFingerprint>, Result<String>)>> =
                thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for _ in 0..workers {
                        handles.push(scope.spawn(|| {
                            let mut local = Vec::new();
                            loop {
                                let index = next.fetch_add(1, Ordering::Relaxed);
                                let Some((filename, cached)) = items.get(index) else {
                                    break;
                                };

                                let result =
                                    installed_file(&self.mods, filename).and_then(|path| {
                                        fingerprint(&path, cached.as_ref(), &Control::default())
                                    });

                                match result {
                                    Ok(identity) => {
                                        let sha1 = identity.sha1.clone();
                                        local.push((index, Some(identity), Ok(sha1)));
                                    }
                                    Err(error) => local.push((index, None, Err(error))),
                                }
                            }

                            local
                        }));
                    }

                    handles
                        .into_iter()
                        .map(|handle| handle.join().unwrap_or_default())
                        .collect()
                });

            for chunk in results {
                for (index, fp, sha1) in chunk {
                    fingerprinted[index] = Some((fp, sha1));
                }
            }
        }

        let mut unique_hashes = Vec::new();
        let mut seen = HashSet::new();

        for (_, result) in fingerprinted.iter().flatten() {
            if let Ok(sha1) = result
                && seen.insert(sha1.as_str())
            {
                unique_hashes.push(sha1.as_str());
            }
        }

        let mut identified: HashMap<String, Result<Arc<Version>>> = HashMap::new();
        let mut batch_errors: HashMap<String, String> = HashMap::new();

        for chunk in unique_hashes.chunks(64) {
            let body = match serde_json::to_vec(&json!({
                "hashes": chunk,
                "algorithm": "sha1",
            })) {
                Ok(body) => body,
                Err(error) => {
                    let message = error.to_string();
                    for &sha1 in chunk {
                        batch_errors.insert(sha1.to_owned(), message.clone());
                    }

                    continue;
                }
            };

            match self
                .client
                .post_json::<HashMap<String, Version>>("version_files", &body)
            {
                Ok(found) => {
                    for (sha1, version) in found {
                        let validated = validate_identified(version, &sha1).map(Arc::new);
                        identified.insert(sha1.to_ascii_lowercase(), validated);
                    }
                }
                Err(error) => {
                    let message = format!("{error:#}");
                    for &sha1 in chunk {
                        batch_errors.insert(sha1.to_owned(), message.clone());
                    }
                }
            }
        }

        let mut by_channel: [Vec<String>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for (sha1, version) in &identified {
            if let Ok(current) = version {
                by_channel[channels(current) - 1].push(sha1.clone());
            }
        }

        let mut updates: HashMap<String, Arc<Version>> = HashMap::new();
        for (index, hashes) in by_channel.into_iter().enumerate() {
            let channel_count = index + 1;
            for chunk in hashes.chunks(64) {
                let body = match serde_json::to_vec(&json!({
                    "hashes": chunk,
                    "algorithm": "sha1",
                    "loaders": [self.code],
                    "game_versions": [&self.game],
                    "version_types": &CHANNELS[..channel_count],
                })) {
                    Ok(body) => body,
                    Err(error) => {
                        let message = error.to_string();
                        for sha1 in chunk {
                            batch_errors.insert(sha1.clone(), message.clone());
                        }

                        continue;
                    }
                };

                match self
                    .client
                    .post_json::<HashMap<String, Version>>("version_files/update", &body)
                {
                    Ok(found) => {
                        for (sha1, version) in found {
                            updates.insert(sha1.to_ascii_lowercase(), Arc::new(version));
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        for sha1 in chunk {
                            batch_errors.insert(sha1.clone(), message.clone());
                        }
                    }
                }
            }
        }

        items
            .iter()
            .zip(fingerprinted)
            .map(|((filename, _), slot)| {
                let (fp, sha1_result) = slot.expect("fingerprint slot populated");
                let checked = match sha1_result {
                    Err(error) => Err(error),
                    Ok(sha1) => {
                        let key = sha1.to_ascii_lowercase();
                        if let Some(message) = batch_errors.get(&key) {
                            Err(anyhow::anyhow!("{message}"))
                        } else {
                            match identified.get(&key) {
                                None => Ok(None),
                                Some(Err(error)) => Err(anyhow::anyhow!("{error:#}")),
                                Some(Ok(current)) => {
                                    let available = updates
                                        .get(&key)
                                        .filter(|latest| {
                                            newer(current, latest, &sha1, &self.game, self.loader)
                                        })
                                        .map(Arc::clone);

                                    Ok(Some(ModVersionCheck {
                                        current: Arc::clone(current),
                                        available,
                                        sha1,
                                    }))
                                }
                            }
                        }
                    }
                };

                (filename.clone(), fp, checked)
            })
            .collect()
    }
}

fn validate_identified(current: Version, sha1: &str) -> Result<Version> {
    checked_id(&current.project_id)?;
    checked_id(&current.id)?;
    ensure!(
        current
            .files
            .iter()
            .any(|file| file.hashes.sha1.eq_ignore_ascii_case(sha1)),
        tr!("Modrinth 返回的模组文件哈希不匹配")
    );
    Ok(current)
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
            control: Control::default(),
            cooldown: None,
        }
    }

    fn identify(&mut self, sha1: &str) -> Result<Option<Version>> {
        let Some(current) = self.version(&format!("version_file/{sha1}?algorithm=sha1"), None)?
        else {
            return Ok(None);
        };

        validate_identified(current, sha1).map(Some)
    }

    fn post_json<T: DeserializeOwned>(&mut self, endpoint: &str, body: &[u8]) -> Result<T> {
        self.request(endpoint, Some(body))?
            .context(tr!("请求 Modrinth"))
    }

    fn version(&mut self, endpoint: &str, body: Option<&[u8]>) -> Result<Option<Version>> {
        self.request(endpoint, body)
    }

    fn request<T: DeserializeOwned>(
        &mut self,
        endpoint: &str,
        body: Option<&[u8]>,
    ) -> Result<Option<T>> {
        let url = format!("{API}/{endpoint}");

        transfer::run(self.lookup(
            &url,
            transfer::Policy::Source(&files::Repository::Official),
            body,
        ))
    }

    // Only Modrinth's read-only version queries can repeat a POST, and only
    // once after a definite 429. Transport failures are not replayed.
    async fn lookup<T: DeserializeOwned>(
        &mut self,
        url: &str,
        policy: transfer::Policy<'_>,
        body: Option<&[u8]>,
    ) -> Result<Option<T>> {
        let mut retried = false;
        loop {
            if let Some((start, delay)) = self.cooldown {
                let remaining = delay.saturating_sub(start.elapsed());
                ensure!(
                    remaining <= Duration::from_secs(60),
                    "Modrinth HTTP 429 (Retry-After: {}s)",
                    remaining.as_secs()
                );
                self.control
                    .until_interrupted(tokio::time::sleep(remaining))
                    .await?;
                self.cooldown = None;
            }

            let reply = transfer::query(url, policy, body, files::METADATA_LIMIT, &self.control)
                .await
                .context(tr!("请求 Modrinth"))?;
            let code = reply.status.as_u16();
            let seconds = |name: &str| reply.headers.get(name)?.to_str().ok()?.parse::<u64>().ok();

            if code == 429 || seconds("x-ratelimit-remaining") == Some(0) {
                let delay = reply
                    .headers
                    .get("retry-after")
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| transfer::retry_after(value, SystemTime::now()))
                    .unwrap_or_else(|| {
                        Duration::from_secs(seconds("x-ratelimit-reset").unwrap_or(60))
                    })
                    .max(Duration::from_secs(1));
                self.cooldown = Some((Instant::now(), delay));
            }

            match code {
                429 if !retried => retried = true,
                404 => return Ok(None),
                _ => {
                    return serde_json::from_slice(&reply.success()?)
                        .context(tr!("解析 Modrinth 返回的数据"));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/modrinth/updates.rs"]
mod tests;
