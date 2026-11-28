use std::{
    fs::{self, File},
    io::{self, BufReader},
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::minecraft::{self, account::OfflineProfile};

const FILE: &str = "offline-accounts.json";

#[derive(Default, Deserialize, Serialize)]
pub(in crate::desktop) struct OfflineAccounts {
    pub profiles: Vec<OfflineProfile>,
    pub active: Option<Uuid>,
}

impl OfflineAccounts {
    pub(in crate::desktop) fn add(&mut self, name: &str) -> Result<Uuid> {
        let profile = self.new_profile(name, None)?;
        let uuid = profile.uuid;
        self.profiles.push(profile);
        self.ensure_active();
        Ok(uuid)
    }

    pub(in crate::desktop) fn select(&mut self, uuid: Uuid) -> Result<()> {
        self.position(uuid)?;
        self.active = Some(uuid);
        Ok(())
    }

    pub(in crate::desktop) fn rename(&mut self, uuid: Uuid, name: &str) -> Result<Uuid> {
        let position = self.position(uuid)?;
        let profile = self.new_profile(name, Some(uuid))?;
        let renamed_uuid = profile.uuid;
        self.profiles[position] = profile;
        if self.active == Some(uuid) {
            self.active = Some(renamed_uuid);
        }
        Ok(renamed_uuid)
    }

    pub(in crate::desktop) fn remove(&mut self, uuid: Uuid) -> Result<()> {
        let position = self.position(uuid)?;
        self.profiles.remove(position);
        self.ensure_active();
        Ok(())
    }

    fn ensure_active(&mut self) {
        if !self
            .active
            .is_some_and(|active| self.profiles.iter().any(|profile| profile.uuid == active))
        {
            self.active = self.profiles.first().map(|profile| profile.uuid);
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
            !self.profiles.iter().any(|existing| {
                Some(existing.uuid) != replacing
                    && (existing.uuid == profile.uuid || existing.name.to_lowercase() == lower)
            }),
            tr!("已有同名离线账户。")
        );
        Ok(profile)
    }
}

pub(in crate::desktop) fn load_accounts() -> Result<OfflineAccounts> {
    read(&minecraft::private_data_dir()?.join(FILE))
}

pub(in crate::desktop) fn update_accounts<T>(
    edit: impl FnOnce(&mut OfflineAccounts) -> Result<T>,
) -> Result<(OfflineAccounts, T)> {
    update(&minecraft::private_data_dir()?, edit)
}

fn read(path: &Path) -> Result<OfflineAccounts> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(OfflineAccounts::default());
        }
        Err(error) => return Err(error).context(tr!("读取离线账户文件")),
    };
    let mut accounts: OfflineAccounts =
        serde_json::from_reader(BufReader::new(file)).context(tr!("解析离线账户文件"))?;
    accounts.ensure_active();
    Ok(accounts)
}

fn update<T>(
    directory: &Path,
    edit: impl FnOnce(&mut OfflineAccounts) -> Result<T>,
) -> Result<(OfflineAccounts, T)> {
    fs::create_dir_all(directory).context(tr!("创建启动器数据目录"))?;
    let _lock = super::lock(&directory.join("offline-accounts.lock"))?;
    let path = directory.join(FILE);
    let mut accounts = read(&path)?;
    let result = edit(&mut accounts)?;
    super::write(&path, &accounts).context(tr!("写入离线账户文件"))?;
    Ok((accounts, result))
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/accounts.rs"]
mod tests;
