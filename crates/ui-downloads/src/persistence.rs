use std::{
    fs::{self, File, OpenOptions},
    io,
    path::PathBuf,
};

use anyhow::{Context as _, Result};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Download, DownloadKind};
use bamboo_minecraft::minecraft::{self, DownloadOptions};
use bamboo_ui_store::store;
use minecraft::settings::GameDownloadSource;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Draft(store::Record),
    Instance(PathBuf),
    Independent,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Paused,
    Failed(String),
    Cancelled,
    PublishingWorld(String),
}

#[derive(Deserialize, Serialize)]
pub struct Record<K = DownloadKind, T = Target> {
    pub version: u8,
    pub title: String,
    pub kind: K,
    pub target: T,
    pub source: GameDownloadSource,
    pub state: State,
}

pub struct Ticket {
    id: Uuid,
    directory: PathBuf,
    cache: PathBuf,
    _lock: File,
}

impl Ticket {
    pub fn create() -> Result<Self> {
        let id = Uuid::new_v4();
        Self::open(id)?.context(tr!("无法锁定下载任务"))
    }

    pub fn open(id: Uuid) -> Result<Option<Self>> {
        let directory = queue_root()?.join(id.to_string());
        let cache = minecraft::data_dir()?
            .join("download-parts")
            .join(id.to_string());
        fs::create_dir_all(&directory)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("task.lock"))?;

        match lock.try_lock() {
            Ok(()) => Ok(Some(Self {
                id,
                directory,
                cache,
                _lock: lock,
            })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn record_path(&self) -> PathBuf {
        self.directory.join("task.json")
    }

    pub fn options(&self, paused: bool) -> DownloadOptions {
        DownloadOptions {
            cache: Some(self.cache.clone()),
            paused,
        }
    }

    pub fn destination(&self) -> Result<PathBuf> {
        Ok(minecraft::data_dir()?
            .join("instances")
            .join(format!("instance-{}", self.id)))
    }

    pub fn finish(self) -> Result<()> {
        match fs::remove_file(self.record_path()) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        let _ = fs::remove_dir_all(&self.cache);
        drop(self._lock);
        let _ = fs::remove_dir_all(&self.directory);

        Ok(())
    }
}

impl Download {
    pub fn save(&self, state: State) -> Result<()> {
        store::write(
            &self.ticket.record_path(),
            &Record {
                version: 1,
                title: self.title.clone(),
                kind: &self.kind,
                target: &self.target,
                source: self.source,
                state,
            },
        )
        .context(tr!("保存下载任务"))
    }
}

pub fn queue_root() -> Result<PathBuf> {
    Ok(minecraft::private_data_dir()?.join("download-queue"))
}
