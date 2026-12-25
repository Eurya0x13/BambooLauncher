//! One entry for every launch and download, available from all pages.
use super::*;
use crate::design_system::{Continuous, Curve};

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
    fraction: Option<f32>,
    tone: StatusTone,
}

impl AppShell {
    /// Launches come first, then running, paused and failed downloads.
    pub(super) fn tasks(&self) -> Vec<Task> {
        let mut launches: Vec<_> = self.game_launch.preparing_ids().collect();
        launches.sort_unstable();
        let mut jobs: Vec<_> = self.downloads.iter().rev().collect();
        jobs.sort_by_key(|job| job.task_priority());

        let launches = launches.into_iter().filter_map(|id| {
            Some(Task {
                target: Target::Launch(id),
                title: self.library.instance(id)?.name.clone(),
                state: self.game_launch.status(id)?.0.to_owned(),
                glyph: IconName::Activity,
                fraction: None,
                tone: StatusTone::Active,
            })
        });

        let jobs = jobs.into_iter().map(|job| {
            let failed = matches!(job.tone(), StatusTone::Danger);
            let fraction = job.fraction().filter(|_| !failed);
            Task {
                target: Target::Download(job.id),
                title: job.task_summary().0.to_owned(),
                state: if fraction.is_some() && matches!(job.tone(), StatusTone::Active) {
                    job.percent()
                } else {
                    job.stage().to_owned()
                },
                glyph: IconName::Download,
                fraction,
                tone: job.tone(),
            }
        });

        launches.chain(jobs).collect()
    }

    pub(super) fn task_button(&self, side: f32, cx: &Context<Self>) -> Option<AnyElement> {
        let tasks = self.tasks();
        let count = tasks.len();
        let task = tasks.into_iter().next()?;
        let target = task.target;
        let active = matches!(self.route, Route::Launch(_) | Route::Download(_));
        let label = if count > 1 {
            tr_format!("进行中的任务，共 {count} 项", count = count)
        } else {
            format!("{} - {}", task.title, task.state)
        };
        let colors = self.home.lighting.frame.colors;
        let face = move |open: bool| {
            Button::animated("active-tasks", label, 400, move |f| {
                let ink = match task.tone {
                    StatusTone::Danger => colors.danger,
                    StatusTone::Warning => colors.warning,
                    _ => colors.accent,
                };
                let fill = if open { 1. } else { f.hover.max(f.depth) };

                row()
                    .relative()
                    .justify_center()
                    .size(px(side))
                    .text_color(ink)
                    .bg(if active {
                        colors.surface_selected
                    } else {
                        colors.surface_hover.opacity(fill)
                    })
                    .g2(Curve::Control)
                    .child(
                        div()
                            .relative()
                            .top(px(f.icon_depth - 2.))
                            .child(effects::glyph(task.glyph, 18., 0., f.icon_scale())),
                    )
                    .children(task.fraction.map(|amount| {
                        div()
                            .absolute()
                            .left(px(7.))
                            .right(px(7.))
                            .bottom(px(4.))
                            .h(METRIC_METER_COMPACT)
                            .bg(colors.border)
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui_kit::relative(amount.clamp(0., 1.)))
                                    .bg(ink),
                            )
                    }))
                    .when(count > 1, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(1.))
                                .right(px(3.))
                                .text_size(TEXT_MICRO.size)
                                .line_height(TEXT_MICRO.line_height)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(count.to_string()),
                        )
                    })
            })
            .selected_in_content(active)
        };

        if count > 1 {
            return Some(self.dropdown("task-picker", popup::Menu::Tasks, face, cx));
        }

        let button = face(false).on_click(cx.listener(move |view, _, window, cx| match target {
            Target::Launch(id) => view.navigate(Route::Launch(id), window, cx),
            Target::Download(id) => view.open_download(id, window, cx),
        }));
        Some(button.into_any_element())
    }
}
