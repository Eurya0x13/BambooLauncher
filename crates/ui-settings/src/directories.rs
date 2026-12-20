use crate::minecraft::{
    self,
    storage::{self, Report},
};
use bamboo_ui_instances::storage::{Copies, DownloadCache};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

#[derive(Default)]
pub struct State {
    pub working: bool,
    pub result: Option<Summary>,
    pub expanded: BTreeMap<PathBuf, usize>,
}

pub enum Location {
    External,
    Private,
}

impl Location {
    pub fn id(&self) -> &'static str {
        match self {
            Self::External => "volume-data",
            Self::Private => "volume-private",
        }
    }

    #[cfg(target_os = "android")]
    pub fn title(&self) -> &'static str {
        match self {
            Self::External => tr!("外部存储"),
            Self::Private => tr!("内部存储"),
        }
    }
}

#[derive(Default)]
pub struct Summary {
    pub reports: Vec<(Location, Report)>,
    pub errors: Vec<String>,
    pub cleanup: Option<Arc<Cleanup>>,
    pub busy: bool,
}

pub struct Cleanup {
    pub data: PathBuf,
    pub private: PathBuf,
    pub files: Copies,
    pub bytes: u64,
}

impl Summary {
    pub fn read(approved: Option<Arc<Cleanup>>) -> Self {
        let mut summary = Self::default();
        let data = minecraft::data_dir();
        let private = minecraft::private_data_dir();

        if let (Ok(data), Ok(private)) = (&data, &private) {
            let cache = DownloadCache { data, private };
            if let Some(approved) = approved {
                let result = if *data == approved.data && *private == approved.private {
                    cache.clean(&approved.files)
                } else {
                    Err(anyhow::anyhow!(tr!("清理清单已变化，请重新扫描。")))
                };

                if let Err(e) = result {
                    summary.errors.push(e.to_string());
                }
            }

            match cache.inspect() {
                Ok(None) => summary.busy = true,
                Ok(Some(files)) if !files.is_empty() => {
                    summary.cleanup = Some(Arc::new(Cleanup {
                        data: data.clone(),
                        private: private.clone(),
                        bytes: files.values().map(|v| v.0).sum(),
                        files,
                    }))
                }
                Ok(Some(_)) => {}
                Err(e) => summary.errors.push(e.to_string()),
            }
        }

        for (location, path) in [(Location::External, data), (Location::Private, private)] {
            match path {
                Ok(path) if summary.reports.iter().any(|(_, v)| v.root == path) => {}
                Ok(path) => match storage::scan(&path) {
                    Ok(report) => summary.reports.push((location, report)),
                    Err(e) => summary.errors.push(format!("{} - {e}", path.display())),
                },
                Err(e) => summary.errors.push(e.to_string()),
            }
        }

        summary.errors.dedup();
        summary
    }
}
