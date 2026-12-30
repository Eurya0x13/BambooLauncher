//! One entry for every launch and download, available from all pages.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Target {
    Launch(ItemId),
    Download(ItemId),
}

pub(super) struct Task {
    pub target: Target,
    pub title: String,
    pub state: String,
    pub glyph: IconName,
    tone: StatusTone,
}

impl Task {
    pub fn ink(&self, colors: Palette) -> Hsla {
        match self.tone {
            StatusTone::Danger => colors.danger,
            StatusTone::Warning => colors.warning,
            _ => colors.accent_ink,
        }
    }
}

impl AppShell {
    fn launch_task(&self, id: ItemId) -> Option<Task> {
        Some(Task {
            target: Target::Launch(id),
            title: self.library.instance(id)?.name.clone(),
            state: self.game_launch.status(id)?.0.to_owned(),
            glyph: IconName::Activity,
            tone: StatusTone::Active,
        })
    }

    /// Only the menu needs the full sorted list. The sidebar displays one icon and a count.
    pub(super) fn task_summary(&self) -> Option<(Task, usize)> {
        let mut count = self.downloads.len();
        let launch = self
            .game_launch
            .preparing_ids()
            .filter_map(|id| self.launch_task(id).map(|task| (id, task)))
            .inspect(|_| count += 1)
            .min_by_key(|(id, _)| *id);
        let first = match launch {
            Some((_, task)) => task,
            None => download_task(
                self.downloads
                    .iter()
                    .rev()
                    .min_by_key(|job| job.task_priority())?,
            ),
        };
        Some((first, count))
    }

    /// Launches come first, then running, paused and failed downloads.
    pub(super) fn tasks(&self) -> Vec<Task> {
        let mut launches: Vec<_> = self.game_launch.preparing_ids().collect();
        launches.sort_unstable();
        let mut jobs: Vec<_> = self.downloads.iter().rev().collect();
        jobs.sort_by_key(|job| job.task_priority());

        launches
            .into_iter()
            .filter_map(|id| self.launch_task(id))
            .chain(jobs.into_iter().map(download_task))
            .collect()
    }
}

fn download_task(job: &bamboo_ui_downloads::Download) -> Task {
    let tone = job.tone();
    Task {
        target: Target::Download(job.id),
        title: job.title.clone(),
        state: if job.fraction().is_some() && matches!(tone, StatusTone::Active) {
            job.percent()
        } else {
            job.stage().to_owned()
        },
        glyph: IconName::Download,
        tone,
    }
}
