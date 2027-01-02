//! The installation view follows the wizard. Keep task control and the live step together.
mod progress;
pub use progress::task_progress;

use super::*;
use bamboo_design::{
    design_system::{
        Button, ButtonState, ButtonVariant, Continuous as _, ControlSize, Curve, IconName,
        content::text::{InlineText, blur_text_in_place, marquee_text},
        elastic_scroll, palette, selection_amount, sized_icon, state_feedback,
        tokens::*,
    },
    page_scaffold::PageScaffold,
};
use bamboo_ui_widgets::{column, empty, muted, row};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, InteractiveElement as _, ParentElement as _, Role, ScrollHandle, Size,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, relative,
};

#[derive(Clone, Copy)]
struct Layout {
    split: bool,
    short: bool,
    island: f32,
}

impl Layout {
    fn new(area: Size<f32>) -> Self {
        let split =
            area.width >= BREAKPOINT_INSTALL_SPLIT && area.height >= BREAKPOINT_INSTALL_MIN_BODY;
        let short = area.height < BREAKPOINT_INSTALL_SHORT;
        let island = (area.height * 0.47)
            .min(area.width * 0.37)
            .min(MEASURE_INSTALL_ISLAND_MAX);
        Self {
            split,
            short,
            island,
        }
    }
}

impl DownloadPage<'_> {
    pub fn download_page(
        &self,
        id: ItemId,
        area: Size<f32>,
        island: Div,
        window: &mut Window,
        cx: &mut App,
    ) -> PageScaffold {
        let layout = Layout::new(area);
        let pad = if layout.short {
            SPACE_S4
        } else {
            REGULAR_PAGE_PADDING
        };
        let back = Button::back("back-from-download", self.parent.title())
            .on_click(self.actions.click(Action::Back));

        let Some(position) = self.downloads.iter().position(|job| job.id == id) else {
            let mut page = PageScaffold::new("no-downloads", tr!("下载"), pad);
            page.place_back(back);
            return page.body(empty(tr!("暂无活动下载。"), cx));
        };

        let job = &self.downloads[position];
        let (title, configuration) = self.description(job);
        let mut page = PageScaffold::new(("download-page", id), title, pad)
            .frame_width(ui_length(INSTALL_MAX_WIDTH).to_pixels(window.rem_size()));
        page.place_back(back);
        if layout.short {
            page = page.header_padding(SPACE_S1, SPACE_S2);
        }

        if self.downloads.len() > 1 {
            // Reveal the active task on navigation or reflow. Progress updates must leave
            // the strip alone while the user scrolls to another task.
            let focus = (id, position, area.width, pad, window.rem_size());
            let state = window.use_keyed_state("download-task-strip", cx, |_, _| {
                (ScrollHandle::new(), None)
            });
            let scroll = state.update(cx, |(scroll, last), _| {
                if *last != Some(focus) {
                    scroll.scroll_to_item(position);
                    *last = Some(focus);
                }

                scroll.clone()
            });

            let tasks = row()
                .id("download-tasks")
                .gap(SPACE_S2)
                .min_w_0()
                .overflow_x_scroll()
                .track_scroll(&scroll)
                .children(self.downloads.iter().map(|other| {
                    let name = other.title.clone();
                    let task = Button::new(("download-task", other.id), name)
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Ghost)
                        .surface_opacity(self.surface_opacity)
                        .selected_row(other.id == id)
                        .on_click(self.actions.click(Action::Open(other.id)));
                    div().flex_none().child(task)
                }));
            page = page.toolbar(tasks);
        }

        let identity = identity(job, configuration, island, layout, cx);
        let queue = self.queue(job, layout, window, cx);
        if !layout.split {
            return page.body(column().gap(SPACE_S4).child(identity).child(queue));
        }

        let gap = if layout.short { SPACE_S4 } else { SPACE_S8 };
        page.fixed_body().body(
            row()
                .size_full()
                .min_h_0()
                .gap(ui_length(gap))
                .child(identity.flex_1().max_h_full())
                .child(queue.flex_1().flex_grow(1.25).min_h_0().max_h_full()),
        )
    }

    fn controls(&self, job: &Download) -> Div {
        let id = job.id;
        let saving = job.progress.stage == Stage::Save;
        let (resume, cancel_disabled) = match &job.state {
            DownloadState::Running {
                paused, cancelling, ..
            } => {
                let (label, glyph) = if *paused {
                    (tr!("继续"), IconName::Play)
                } else {
                    (tr!("暂停"), IconName::Pause)
                };
                let toggle = Button::labeled_icon("pause-download", label, glyph)
                    .state(ButtonState::disabled_if(*cancelling || saving))
                    .on_click(self.actions.click(Action::Toggle(id)));
                let saving_pack = saving && matches!(job.kind, DownloadKind::PackUpdate { .. });
                (toggle, *cancelling || saving_pack)
            }
            DownloadState::Failed(_) => (
                Button::labeled_icon("retry-download", tr!("重试"), IconName::RefreshCw)
                    .on_click(self.actions.click(Action::Retry(id))),
                false,
            ),
        };

        row()
            .flex_none()
            .flex_wrap()
            .justify_end()
            .gap(ui_length(SPACE_S2))
            .child(
                Button::new("cancel-download", tr!("取消任务"))
                    .tile()
                    .variant(ButtonVariant::DangerOutline)
                    .state(ButtonState::disabled_if(cancel_disabled))
                    .on_click(self.actions.click(Action::Cancel(id))),
            )
            .child(resume.variant(ButtonVariant::Primary))
    }

    fn queue(&self, job: &Download, layout: Layout, window: &mut Window, cx: &mut App) -> Div {
        let mut steps = job.kind.stages(&job.progress);
        let current = job.kind.queue_stage(job.progress.stage);
        let position = locate_step(&mut steps, current);
        let counter = InlineText::new(("install-step-count", job.id))
            .number("current", (position + 1).to_string(), (position + 1) as u64)
            .fixed(" / ")
            .number("total", steps.len().to_string(), steps.len() as u64);
        let pad = if layout.short { SPACE_S3 } else { SPACE_S5 };
        let gap = if layout.short { SPACE_S2 } else { SPACE_S4 };
        let inset = ui_length(SPACE_S3);
        let title = row()
            .flex_none()
            .px(inset)
            .justify_between()
            .child(TEXT_H3.apply(div().child(tr!("安装任务"))))
            .child(TEXT_LABEL.apply(div().text_color(palette(cx).text_muted).child(counter)));
        let items = steps
            .into_iter()
            .enumerate()
            .map(|(index, stage)| {
                let caption = job.kind.queue_label(stage);
                if stage == current {
                    self.live_step(job, caption, layout, window, cx)
                } else {
                    step(index, caption, stage < current, layout, cx)
                }
            })
            .collect::<Vec<_>>();

        let mut list = column().gap_0();
        if layout.split {
            // Scroll only on a stage change, never on every file or byte update.
            let key = ("install-active-step", job.id);
            let state = window.use_keyed_state(key, cx, |_, _| (ScrollHandle::new(), None));
            let scroll = state.update(cx, |(scroll, last), _| {
                let focus = (current, position, !job.in_progress());
                if *last != Some(focus) {
                    scroll.scroll_to_item(position);
                    *last = Some(focus);
                }
                scroll.clone()
            });
            let viewport = list
                .id("install-task-list")
                .role(Role::List)
                .aria_label(tr!("安装任务"))
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .children(items);
            list = div()
                .relative()
                .min_h_0()
                .flex()
                .flex_col()
                .child(elastic_scroll(&scroll, viewport))
                .child(Scrollbar::vertical(&scroll).id("install-scrollbar"));
        } else {
            list = list.children(items);
        }

        column()
            .gap(ui_length(gap))
            .p(ui_length(pad))
            .bg(self.surface)
            .g2(Curve::Panel)
            .child(title)
            .child(list)
            .child(self.controls(job))
    }

    fn live_step(
        &self,
        job: &Download,
        caption: &'static str,
        layout: Layout,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let colors = palette(cx);
        let tone = job.tone();
        let active = matches!(tone, StatusTone::Active);
        let color = tone.color(colors);
        let label = match job.state {
            DownloadState::Running {
                cancelling: true, ..
            } => tr!("正在取消"),
            DownloadState::Running { paused: true, .. } => tr!("已暂停"),
            DownloadState::Running { .. } => tr!("进行中"),
            DownloadState::Failed(_) => tr!("安装失败"),
        };
        let icon = match tone {
            StatusTone::Warning => IconName::Pause,
            StatusTone::Danger => IconName::TriangleAlert,
            _ => IconName::Download,
        };
        let mark = row()
            .size(ui_length(ICON_LARGE))
            .justify_center()
            .flex_none()
            .text_color(color)
            .child(sized_icon(icon, ICON_INLINE));

        let status = TEXT_LABEL
            .apply(div().flex_none().text_color(color))
            .when(active, |el| el.font_weight(gpui_kit::FontWeight::SEMIBOLD))
            .child(blur_text_in_place(("transfer-status", job.id), label));
        let heading = row()
            .id("install-current")
            .role(Role::Status)
            .gap(ui_length(SPACE_S2))
            .child(state_feedback(job.pause_changed_at, mark))
            .child(TEXT_ACTION.apply(div().flex_1().min_w_0().child(caption)))
            .child(TEXT_LABEL.label_group(status, label));

        let (background, pulse) = match job.state {
            DownloadState::Running {
                cancelling: false,
                paused,
                ..
            } => {
                let key = ("download-paused", job.id).into();
                let amount = selection_amount(key, paused, window, cx);
                let paused_fill = self.surface.blend(colors.warning.opacity(0.09));
                let fill = colors.surface_selected.blend(paused_fill.opacity(amount));
                (fill, pause_pulse(amount))
            }
            _ => (self.surface.blend(color.opacity(0.09)), 0.),
        };
        let file = job.progress.file.as_deref().filter(|file| !file.is_empty());
        // Byte and file totals can change every sample. Only transition the slower rate readouts.
        let totals = transfer_totals(&job.progress);
        let rate = job
            .rate
            .current()
            .filter(|rate| active && rate.is_finite() && *rate > 0.);
        let pad = if layout.short { SPACE_S2 } else { SPACE_S3 };
        // The meter moves with the job. Keying it by row would recreate its
        // wave and counter on the very first frame of a stage change.
        let mut live = column()
            .id(("install-live-task", job.id))
            .role(Role::ListItem)
            .relative()
            .flex_none()
            .py(ui_length(pad))
            .px(ui_length(SPACE_S3))
            .gap(ui_length(SPACE_S2))
            .bg(background)
            .g2(Curve::Control)
            .when(pulse > 0., |row| {
                let inset = relative(0.5 - 0.2 * pulse);
                row.child(
                    div()
                        .absolute()
                        .left(ui_length(STROKE_SELECTION))
                        .top(inset)
                        .bottom(inset)
                        .w(ui_length(STROKE_SELECTION))
                        .bg(if active { colors.accent } else { color }.opacity(pulse))
                        .g2(Curve::Pill),
                )
            })
            .child(heading)
            .children(file.map(|name| TEXT_LABEL.apply(muted(name.to_owned(), cx).truncate())));
        if !totals.is_empty() || rate.is_some() {
            live = live.child(
                row()
                    .id(("transfer-totals", job.id))
                    .min_w_0()
                    .flex_wrap()
                    .gap_x(ui_length(SPACE_S3))
                    .gap_y(ui_length(SPACE_MICRO))
                    .text_color(colors.text_muted)
                    .children(
                        totals
                            .into_iter()
                            .map(|text| TEXT_CAPTION.label(div(), text)),
                    )
                    .children(rate.map(|rate| {
                        let speed = InlineText::new(("transfer-rate", job.progress.stage as usize))
                            .quantity("speed", speed_label(rate), rate.round() as u64);
                        TEXT_CAPTION.apply(div().child(speed))
                    }))
                    .children(
                        remaining_seconds(&job.progress, rate)
                            .map(|secs| remaining_label(job.progress.stage, secs)),
                    ),
            );
        }
        if job.in_progress() {
            live = live.child(progress::download_progress(job, active, window, cx));
        }
        if let DownloadState::Failed(message) = &job.state {
            let phase = job.kind.stage_label(job.progress.stage);
            let item = file.unwrap_or(&job.title);
            let details = tr_format!(
                "{}\n失败阶段 - {phase}\n{item}\n\n{message}",
                job.title,
                phase = phase,
                item = item,
                message = message
            );
            live = live
                .child(
                    TEXT_BODY.apply(
                        div()
                            .id("install-error")
                            .role(Role::Alert)
                            .whitespace_normal()
                            .child(message.clone()),
                    ),
                )
                .child(
                    row().justify_end().child(
                        Button::labeled_icon(
                            "copy-install-error",
                            tr!("复制错误详情"),
                            IconName::Copy,
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ControlSize::Small)
                        .on_click(self.actions.click(Action::CopyError(details))),
                    ),
                );
        }
        div().flex_none().child(live)
    }
}

/// The task edge is visible only between running and paused, in either direction.
fn pause_pulse(amount: f32) -> f32 {
    4. * amount * (1. - amount)
}

fn locate_step(steps: &mut Vec<Stage>, current: Stage) -> usize {
    // The running job can discover a requirement absent from the original plan.
    steps.binary_search(&current).unwrap_or_else(|index| {
        steps.insert(index, current);
        index
    })
}

fn step(index: usize, caption: &'static str, done: bool, layout: Layout, cx: &App) -> Div {
    let colors = palette(cx);
    let height = if layout.short {
        BUTTON_MEDIUM
    } else {
        INSTALL_TASK_ROW_HEIGHT
    };
    let mark = row()
        .size(ui_length(ICON_LARGE))
        .flex_none()
        .justify_center()
        .rounded_full()
        .when_else(
            done,
            |el| {
                el.bg(colors.surface_selected)
                    .text_color(colors.accent_ink)
                    .child(sized_icon(IconName::Check, ICON_SMALL))
            },
            |el| {
                el.bg(colors.control_surface())
                    .child(TEXT_LABEL.apply(div().child((index + 1).to_string())))
            },
        );

    let label = if done {
        tr!("已完成")
    } else {
        tr!("等待中")
    };
    div().flex_none().child(
        row()
            .id(("install-task", index))
            .role(Role::ListItem)
            .aria_label(format!("{caption} · {label}"))
            .min_h(ui_length(height))
            .px(ui_length(SPACE_S3))
            .gap(ui_length(SPACE_S2))
            .text_color(if done { colors.text } else { colors.text_muted })
            .child(mark)
            .child(TEXT_BODY.apply(div().flex_1().min_w_0().child(caption))),
    )
}

fn identity(job: &Download, description: String, island: Div, layout: Layout, cx: &App) -> Div {
    let source = if matches!(
        job.kind,
        DownloadKind::Instance { .. } | DownloadKind::LoaderChange { .. }
    ) || job.kind.is_pack()
    {
        Some(match job.source {
            GameDownloadSource::Official => tr!("官方源"),
            GameDownloadSource::Bmclapi => "BMCLAPI",
            GameDownloadSource::Auto => tr!("自动选择"),
        })
    } else {
        None
    };
    let details = description
        .strip_prefix(&job.title)
        .and_then(|text| text.strip_prefix(" - "))
        .unwrap_or(&description);
    let title = if layout.short { TEXT_H2 } else { TEXT_DISPLAY };
    let information = column()
        .w_full()
        .gap(ui_length(SPACE_S1))
        .when(layout.split, |el| el.items_center().text_center())
        .child(
            title
                .apply(
                    div()
                        .w_full()
                        .min_w_0()
                        .child(marquee_text(("task-title", job.id), job.title.clone())),
                )
                .font(title_font(gpui_kit::FontWeight::NORMAL)),
        )
        .when(!details.is_empty() && details != job.title, |el| {
            el.child(TEXT_BODY.apply(muted(details.to_owned(), cx).w_full().truncate()))
        })
        .children(source.map(|source| {
            let text = format!("{} · {source}", tr!("下载源"));
            TEXT_CAPTION.apply(muted(text, cx))
        }));

    column()
        .gap(ui_length(if layout.short { SPACE_S2 } else { SPACE_S5 }))
        .justify_center()
        .when(layout.split, |el| {
            el.child(island.min_h_0().h(ui_length(px(layout.island))))
        })
        .child(information.flex_none())
}

/// The LAN installer owns a running job, not a persistent download queue entry.
pub fn install_progress(state: &Progress, window: &mut Window, cx: &mut App) -> Div {
    let label = state.stage.label();
    let reading = Reading::from_progress(state);
    let totals = install_totals(state);
    let bar = progress::meter(
        "lan-install-progress".into(),
        label,
        reading,
        true,
        window,
        cx,
    );
    column()
        .w_full()
        .gap(ui_length(SPACE_S2))
        .child(TEXT_ACTION.label(div(), label))
        .child(bar)
        .when(!totals.is_empty(), |body| {
            body.child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap_x(ui_length(SPACE_S3))
                    .text_color(palette(cx).text_muted)
                    .children(
                        totals
                            .into_iter()
                            .map(|text| TEXT_CAPTION.label(div(), text)),
                    ),
            )
        })
}

fn install_totals(state: &Progress) -> Vec<String> {
    if Reading::from_progress(state).is_none() {
        return Vec::new();
    }
    transfer_totals(state)
}

/// Byte totals and rates are stage-local. Never extrapolate a whole installation from one file.
fn transfer_totals(progress: &Progress) -> Vec<String> {
    let mut labels = Vec::new();
    if progress.total_bytes > 0 || progress.bytes > 0 {
        let transferred = progress.bytes as f64 / 1048576.;
        let total = progress.total_bytes as f64 / 1048576.;
        labels.push(if total > 0. {
            format!("{transferred:.1} / {total:.1} MiB")
        } else {
            tr_format!("已接收 {transferred:.1} MiB", transferred = transferred)
        });
    }

    if progress.total_files > 0 {
        let label = if progress.stage == Stage::WorldFiles {
            tr!("已复制")
        } else {
            tr!("已校验")
        };
        labels.push(tr_format!(
            "{} {}/{} 个文件",
            label,
            progress.files,
            progress.total_files
        ));
    }
    labels
}

fn remaining_seconds(progress: &Progress, rate: Option<f64>) -> Option<u64> {
    let rate = rate.filter(|r| r.is_finite() && *r > 0.)?;
    let bytes = progress.total_bytes.saturating_sub(progress.bytes);
    (bytes > 0).then(|| (bytes as f64 / rate).ceil() as u64)
}

fn remaining_label(stage: Stage, secs: u64) -> Div {
    let minutes = (secs / 60).to_string();
    let seconds = format!("{:02}", secs % 60);
    let time = format!("{minutes}:{seconds}");
    let label = tr_format!("剩余约 {time}", time = time);
    let Some((prefix, suffix)) = label.split_once(&time) else {
        return TEXT_CAPTION.label(div(), label);
    };
    // At 1:00 → 0:59 the seconds also move backwards. Keep the localized
    // words on either side of the clock and leave the separator stationary.
    let clock = InlineText::new(("transfer-eta", stage as usize))
        .fixed(prefix.to_owned())
        .number("minutes", minutes, secs)
        .fixed(":")
        .number("seconds", seconds, secs)
        .fixed(suffix.to_owned());
    TEXT_CAPTION.apply(TEXT_CAPTION.label_group(div(), &label).child(clock))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_feedback_is_local_to_the_transition() {
        assert_eq!(pause_pulse(0.), 0.);
        assert_eq!(pause_pulse(1.), 0.);
        assert_eq!(pause_pulse(0.5), 1.);
        assert_eq!(pause_pulse(0.25), pause_pulse(0.75));
    }

    #[test]
    fn only_split_when_the_remaining_viewport_can_hold_the_actions() {
        let layout = |width, height| Layout::new(Size { width, height });
        let width = BREAKPOINT_INSTALL_SPLIT;
        let height = BREAKPOINT_INSTALL_MIN_BODY;
        assert!(!layout(width - 1., height).split);
        assert!(!layout(width, height - 1.).split);
        assert!(layout(width, height).split);
        assert!(layout(800., 310.).short);
        assert!(!layout(1280., BREAKPOINT_INSTALL_SHORT).short);
        assert_eq!(layout(1920., 1000.).island, MEASURE_INSTALL_ISLAND_MAX);
    }

    #[test]
    fn an_unplanned_stage_is_visible_once_and_in_order() {
        let mut steps = vec![Stage::Metadata, Stage::Assets, Stage::Save];
        assert_eq!(locate_step(&mut steps, Stage::Client), 1);
        assert_eq!(locate_step(&mut steps, Stage::Client), 1);
        assert_eq!(locate_step(&mut steps, Stage::Save), 3);
        assert_eq!(steps.len(), 4);
    }

    #[test]
    fn remaining_time_needs_a_known_total_and_active_transfer() {
        let mut p = Progress {
            stage: Stage::Client,
            bytes: 1048576,
            ..Progress::default()
        };
        let rate = Some(1048576.);
        assert_eq!(transfer_totals(&p).len(), 1);
        assert_eq!(remaining_seconds(&p, rate), None);
        p.total_bytes = 91 * 1048576;
        assert_eq!(transfer_totals(&p), ["1.0 / 91.0 MiB"]);
        for invalid in [
            None,
            Some(0.),
            Some(-1.),
            Some(f64::NAN),
            Some(f64::INFINITY),
        ] {
            assert_eq!(remaining_seconds(&p, invalid), None);
        }
        assert_eq!(remaining_seconds(&p, rate), Some(90));
        p.bytes = p.total_bytes - 1;
        assert_eq!(remaining_seconds(&p, rate), Some(1));
        p.bytes = p.total_bytes;
        assert_eq!(remaining_seconds(&p, rate), None);
    }

    #[test]
    fn lan_install_readout_tracks_the_meter_and_hides_stale_totals() {
        let mut p = Progress {
            stage: Stage::Client,
            bytes: 1048576,
            ..Progress::default()
        };
        assert!(install_totals(&p).is_empty());
        p.total_files = 4;
        p.files = 1;
        assert!(install_totals(&p).last().unwrap().contains("1/4"));
        p.total_bytes = 2097152;
        assert_eq!(install_totals(&p)[0], "1.0 / 2.0 MiB");
        p.stage = Stage::Save;
        assert!(install_totals(&p).is_empty());
    }

    #[test]
    fn transfer_rate_uses_the_sampled_unit_boundary() {
        assert_eq!(speed_label(512. * 1024.), "512 KiB/s");
        assert_eq!(speed_label(1048576.), "1.0 MiB/s");
        assert_eq!(speed_label(1572864.), "1.5 MiB/s");
    }
}
