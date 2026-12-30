use crate::design_system::tokens::MOTION_FADE_OUT;
use bamboo_storage::storage::{self, Report};
use bamboo_ui_storage::{Copies, DownloadCache};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

#[derive(Default)]
pub struct State {
    pub working: bool,
    pub result: Option<Summary>,
    pub expanded: BTreeMap<PathBuf, usize>,
    fading: BTreeMap<PathBuf, (usize, Instant)>,
}

impl State {
    /// Retain just the departing page while the disclosure fades. Closed
    /// folders otherwise do no file lookup or per-row layout work.
    pub fn visible_page(&self, path: &Path, now: Instant) -> Option<usize> {
        self.expanded.get(path).copied().or_else(|| {
            let (page, end) = self.fading.get(path)?;
            (now < *end).then_some(*page)
        })
    }

    pub fn toggle(&mut self, path: &Path, now: Instant, reduce_motion: bool) {
        self.fading
            .retain(|_, (_, end)| now < *end && !reduce_motion);
        if let Some(page) = self.expanded.remove(path) {
            if !reduce_motion {
                self.fading
                    .insert(path.to_owned(), (page, now + MOTION_FADE_OUT));
            }
        } else {
            let page = self.fading.remove(path).map_or(0, |(page, _)| page);
            self.expanded.insert(path.to_owned(), page);
        }
    }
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
        let data = bamboo_platform::data_dir();
        let private = bamboo_platform::private_data_dir();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_and_reversing_a_folder_keeps_the_departing_page() {
        let mut state = State::default();
        let now = Instant::now();
        let path = Path::new("instances");
        state.expanded.insert(path.into(), 2);
        state.toggle(path, now, false);
        assert!(!state.expanded.contains_key(path));
        assert_eq!(state.visible_page(path, now), Some(2));
        assert_eq!(state.visible_page(path, now + MOTION_FADE_OUT), None);

        state.toggle(path, now + MOTION_FADE_OUT / 2, false);
        assert_eq!(state.expanded.get(path), Some(&2));
        state.toggle(path, now + MOTION_FADE_OUT, true);
        assert_eq!(state.visible_page(path, now + MOTION_FADE_OUT), None);
    }
}
