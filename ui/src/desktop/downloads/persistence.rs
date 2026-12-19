use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader},
    path::PathBuf,
};

use anyhow::{Context as _, Result};
use gpui_kit::{Context, Window};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{AppShell, Download, DownloadKind, DownloadOptions, DownloadState, minecraft, store};
use minecraft::settings::GameDownloadSource;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Target {
    Draft(store::Record),
    Instance(PathBuf),
    Independent,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    Running,
    Paused,
    Failed(String),
    Cancelled,
    PublishingWorld(String),
}

#[derive(Deserialize, Serialize)]
struct Record<K = DownloadKind, T = Target> {
    version: u8,
    title: String,
    kind: K,
    target: T,
    source: GameDownloadSource,
    state: State,
}

pub(super) struct Ticket {
    id: Uuid,
    directory: PathBuf,
    cache: PathBuf,
    _lock: File,
}

impl Ticket {
    pub(super) fn create() -> Result<Self> {
        let id = Uuid::new_v4();
        Self::open(id)?.context(tr!("无法锁定下载任务"))
    }

    fn open(id: Uuid) -> Result<Option<Self>> {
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

    fn record_path(&self) -> PathBuf {
        self.directory.join("task.json")
    }

    pub(super) fn options(&self, paused: bool) -> DownloadOptions {
        DownloadOptions {
            cache: Some(self.cache.clone()),
            paused,
        }
    }

    pub(super) fn destination(&self) -> Result<PathBuf> {
        Ok(minecraft::data_dir()?
            .join("instances")
            .join(format!("instance-{}", self.id)))
    }

    pub(super) fn finish(self) -> Result<()> {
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
    pub(super) fn save(&self, state: State) -> Result<()> {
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

fn queue_root() -> Result<PathBuf> {
    Ok(minecraft::private_data_dir()?.join("download-queue"))
}

impl AppShell {
    pub(in crate::desktop) fn restore_downloads(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        let entries = match fs::read_dir(queue_root()?) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                #[cfg(target_os = "android")]
                {
                    crate::android::take_download_action();
                    self.publish_downloads(cx);
                }
                return Ok(0);
            }
            Err(error) => return Err(error.into()),
        };
        let mut failed = 0;

        for entry in entries {
            let restored = (|| -> Result<()> {
                let entry = entry?;
                let Ok(id) = Uuid::parse_str(&entry.file_name().to_string_lossy()) else {
                    return Ok(());
                };

                let Some(ticket) = Ticket::open(id)? else {
                    return Ok(());
                };

                let record = match File::open(ticket.record_path()) {
                    Ok(file) => serde_json::from_reader::<_, Record>(BufReader::new(file))?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                    Err(error) => return Err(error.into()),
                };

                anyhow::ensure!(record.version == 1, "未知的下载任务记录格式");

                self.restore_download(ticket, record, window, cx)
            })();

            if let Err(error) = restored {
                log::warn!("Restore download: {error:#}");
                failed += 1;
            }
        }

        #[cfg(target_os = "android")]
        {
            self.notification_action(cx);
            self.publish_downloads(cx);
        }
        self.instance_list
            .refresh(&self.library.instances, window, cx);

        Ok(failed)
    }

    fn restore_download(
        &mut self,
        ticket: Ticket,
        record: Record,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if matches!(record.state, State::Cancelled) {
            record.kind.release_imports();
            return ticket.finish();
        }

        if record.kind.creates_instance() {
            let destination = ticket.destination()?;
            if self
                .library
                .instances
                .iter()
                .any(|instance| instance.directory.as_ref() == Some(&destination))
            {
                record.kind.release_imports();
                return ticket.finish();
            }
        }

        let id = match &record.target {
            Target::Draft(draft) => {
                let id = self.library.allocate_id();
                self.library
                    .instances
                    .insert(0, draft.clone().into_instance(id)?);
                id
            }
            Target::Instance(directory) => {
                let instance = self
                    .library
                    .instances
                    .iter()
                    .find(|instance| instance.directory.as_ref() == Some(directory))
                    .context(tr!("目标实例目录不存在"))?;

                if let DownloadKind::PackUpdate { plan, .. } = &record.kind
                    && instance
                        .pack
                        .as_ref()
                        .is_some_and(|pack| pack.record.version_id == plan.target.id)
                {
                    return ticket.finish();
                }

                if let State::PublishingWorld(folder) = &record.state
                    && instance
                        .worlds
                        .iter()
                        .any(|world| world.record.folder == *folder)
                {
                    record.kind.release_imports();
                    return ticket.finish();
                }

                instance.id
            }
            Target::Independent => self.library.allocate_id(),
        };
        let paused = matches!(record.state, State::Paused);
        let state = match record.state {
            State::Failed(error) => DownloadState::Failed(error),
            _ if self.instance_busy(id) => {
                DownloadState::Failed(tr!("实例正在使用，请稍后重试下载。").into())
            }
            _ => record
                .kind
                .start(record.source, ticket.options(paused))
                .unwrap_or_else(|error| DownloadState::Failed(format!("{error:#}"))),
        };
        let running = matches!(state, DownloadState::Running { .. });
        let download = Download {
            id,
            title: record.title,
            progress: record.kind.initial_progress(),
            kind: record.kind,
            state,
            source: record.source,
            pause_changed_at: None,
            ticket,
            target: record.target,
        };

        self.downloads.push(download);

        if running {
            self.watch_download(id, window, cx);
        }

        Ok(())
    }
}
