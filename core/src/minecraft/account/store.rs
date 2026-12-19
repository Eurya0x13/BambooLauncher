use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Write},
    path::Path,
    sync::{Arc, LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use super::microsoft::Session;
use super::{OfflineProfile, external, microsoft};
use crate::minecraft;

const FILE: &str = "accounts.json";
const LEGACY_FILE: &str = "offline-accounts.json";

#[derive(Default, Deserialize, Serialize)]
pub struct Accounts {
    pub profiles: Vec<OfflineProfile>,
    pub active: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub microsoft: Vec<microsoft::Account>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external: Vec<external::Account>,
}

impl Accounts {
    pub fn add(&mut self, name: &str) -> Result<Uuid> {
        let profile = self.new_profile(name, None)?;
        let uuid = profile.uuid;
        self.profiles.push(profile);
        self.ensure_active();

        Ok(uuid)
    }

    pub fn select(&mut self, uuid: Uuid) -> Result<()> {
        ensure!(self.contains(uuid), tr!("该账户已被修改或移除"));
        self.active = Some(uuid);
        Ok(())
    }

    pub fn rename(&mut self, uuid: Uuid, name: &str) -> Result<Uuid> {
        let position = self.position(uuid)?;
        let mut profile = self.new_profile(name, Some(uuid))?;
        profile.skin = self.profiles[position].skin.take();
        profile.cape = self.profiles[position].cape;
        let renamed_uuid = profile.uuid;
        self.profiles[position] = profile;

        if self.active == Some(uuid) {
            self.active = Some(renamed_uuid);
        }

        Ok(renamed_uuid)
    }

    pub fn set_external(&mut self, account: external::Account) -> Result<()> {
        let key = account.key();
        if let Some(existing) = self.external.iter_mut().find(|a| a.key() == key) {
            *existing = account;
        } else {
            ensure!(!self.contains(key), tr!("账户标识冲突。"));
            self.external.push(account);
        }

        self.ensure_active();
        Ok(())
    }

    pub fn set_cape(&mut self, uuid: Uuid, cape: Option<Uuid>) -> Result<()> {
        let index = self.position(uuid)?;
        self.profiles[index].cape = cape;
        Ok(())
    }

    pub fn set_skin(&mut self, uuid: Uuid, skin: Option<super::skin::Skin>) -> Result<()> {
        let index = self.position(uuid)?;
        self.profiles[index].skin = skin;
        Ok(())
    }

    pub fn set_microsoft(&mut self, account: microsoft::Account) -> Result<()> {
        ensure!(
            !self.external.iter().any(|a| a.key() == account.uuid),
            tr!("账户标识冲突。")
        );
        ensure!(
            !self
                .profiles
                .iter()
                .any(|profile| profile.uuid == account.uuid),
            tr!("此玩家标识已由离线账户使用。")
        );

        if let Some(existing) = self
            .microsoft
            .iter_mut()
            .find(|existing| existing.uuid == account.uuid)
        {
            *existing = account;
        } else {
            self.microsoft.push(account);
        }

        self.ensure_active();

        Ok(())
    }

    pub fn remove(&mut self, uuid: Uuid) -> Result<()> {
        if let Some(position) = self
            .microsoft
            .iter()
            .position(|account| account.uuid == uuid)
        {
            self.microsoft.remove(position);
        } else if let Some(position) = self.external.iter().position(|a| a.key() == uuid) {
            self.external.remove(position);
        } else {
            let position = self.position(uuid)?;
            self.profiles.remove(position);
        }

        self.ensure_active();
        Ok(())
    }

    fn keys(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.profiles
            .iter()
            .map(|p| p.uuid)
            .chain(self.microsoft.iter().map(|p| p.uuid))
            .chain(self.external.iter().map(|p| p.key()))
    }

    fn contains(&self, uuid: Uuid) -> bool {
        self.keys().any(|key| key == uuid)
    }

    fn ensure_active(&mut self) {
        if !self.active.is_some_and(|active| self.contains(active)) {
            self.active = self
                .profiles
                .first()
                .map(|profile| profile.uuid)
                .or_else(|| self.microsoft.first().map(|profile| profile.uuid))
                .or_else(|| self.external.first().map(external::Account::key));
        }
    }

    fn position(&self, uuid: Uuid) -> Result<usize> {
        self.profiles
            .iter()
            .position(|profile| profile.uuid == uuid)
            .context(tr!("该离线账户已被修改或移除"))
    }

    fn new_profile(&self, name: &str, replacing: Option<Uuid>) -> Result<OfflineProfile> {
        let profile = OfflineProfile::new(name)?;
        let lower = profile.name.to_lowercase();
        ensure!(
            !self
                .microsoft
                .iter()
                .any(|existing| existing.uuid == profile.uuid)
                && !self.external.iter().any(|a| a.key() == profile.uuid)
                && !self.profiles.iter().any(|existing| {
                    Some(existing.uuid) != replacing
                        && (existing.uuid == profile.uuid || existing.name.to_lowercase() == lower)
                }),
            tr!("已有同名离线账户。")
        );
        Ok(profile)
    }
}

pub fn load_accounts() -> Result<Accounts> {
    read_accounts(&minecraft::private_data_dir()?)
}

pub fn update_accounts<T>(edit: impl FnOnce(&mut Accounts) -> Result<T>) -> Result<(Accounts, T)> {
    update(&minecraft::private_data_dir()?, edit)
}

fn read(path: &Path) -> Result<Accounts> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Accounts::default());
        }
        Err(error) => return Err(error).context(tr!("读取账户文件")),
    };
    let mut accounts: Accounts =
        serde_json::from_reader(BufReader::new(file)).context(tr!("解析账户文件"))?;
    accounts.ensure_active();
    Ok(accounts)
}

fn read_accounts(directory: &Path) -> Result<Accounts> {
    let path = directory.join(FILE);
    if path.try_exists()? {
        read(&path)
    } else {
        read(&directory.join(LEGACY_FILE))
    }
}

fn update<T>(
    directory: &Path,
    edit: impl FnOnce(&mut Accounts) -> Result<T>,
) -> Result<(Accounts, T)> {
    fs::create_dir_all(directory).context(tr!("创建启动器数据目录"))?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(directory.join("offline-accounts.lock"))?;
    let deadline = Instant::now() + Duration::from_secs(1);

    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error).context(tr!("另一个进程正在修改相关数据")),
        }
    }

    let path = directory.join(FILE);
    let mut accounts = read_accounts(directory)?;
    let mut previous: std::collections::HashSet<_> = accounts.keys().collect();
    let result = edit(&mut accounts)?;

    write(&path, &accounts).context(tr!("写入账户文件"))?;

    for key in accounts.keys() {
        previous.remove(&key);
    }

    for key in previous {
        super::head::forget(directory, key);
        super::skin::forget_wardrobe(directory, key);
    }

    Ok((accounts, result))
}

fn write(path: &Path, accounts: &Accounts) -> Result<()> {
    // NamedTempFile uses private permissions on Unix. On Windows the file
    // inherits the ACL of the current user's application data directory.
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut staged, accounts)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    staged.persist(path)?;

    Ok(())
}

type SessionSlot = Arc<Mutex<Option<CachedSession>>>;

#[derive(Default)]
struct Sessions(Mutex<HashMap<Uuid, SessionSlot>>);

static SESSIONS: LazyLock<Sessions> = LazyLock::new(Sessions::default);

struct CachedSession {
    credential: [u8; 32],
    session: Session,
}

fn credential(account: &microsoft::Account) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(account.client_id.as_bytes());
    digest.update(account.refresh_token.as_bytes());
    digest.finalize().into()
}

pub fn restore_microsoft_session(uuid: Uuid) -> Result<String> {
    Ok(minecraft_session(uuid)?.name)
}

pub fn forget_microsoft_session(uuid: Uuid) {
    if let Ok(mut sessions) = SESSIONS.0.lock() {
        sessions.remove(&uuid);
    }
}

pub(crate) fn minecraft_session(uuid: Uuid) -> Result<Session> {
    SESSIONS.session(
        &minecraft::private_data_dir()?,
        uuid,
        microsoft::Account::refresh,
    )
}

impl Sessions {
    fn session(
        &self,
        directory: &Path,
        uuid: Uuid,
        refresh: impl FnOnce(&microsoft::Account) -> Result<(microsoft::Account, Session)>,
    ) -> Result<Session> {
        // A startup restore and a game launch can request the same account.
        // Serialize the exchange for that account without blocking other accounts.
        let slot = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!(tr!("无法读取微软会话。")))?
            .entry(uuid)
            .or_default()
            .clone();
        let mut cached = slot
            .lock()
            .map_err(|_| anyhow::anyhow!(tr!("无法读取微软会话。")))?;
        let account = read_accounts(directory)?
            .microsoft
            .into_iter()
            .find(|a| a.uuid == uuid)
            .context(tr!("该账户已被修改或移除"))?;
        let original = credential(&account);

        if let Some(entry) = &*cached
            && entry.credential == original
            && entry.session.reusable()
        {
            return Ok(entry.session.clone());
        }

        *cached = None;
        let (refreshed, session) = refresh(&account)?;
        let renewed = credential(&refreshed);
        update(directory, |saved| {
            let current = saved
                .microsoft
                .iter_mut()
                .find(|a| a.uuid == uuid)
                .context(tr!("该账户已被修改或移除"))?;
            ensure!(
                credential(current) == original,
                tr!("微软账户已重新授权，请重试。")
            );
            *current = refreshed;
            Ok(())
        })?;
        *cached = Some(CachedSession {
            credential: renewed,
            session: session.clone(),
        });

        Ok(session)
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/accounts.rs"]
mod tests;
