//! The left column shows and launches the instance. The right side holds its sections.
//! Phones use the same two columns. A narrow page puts the name above the content.
use super::*;
use crate::design_system::sized_icon;
use crate::desktop::home::Wings;
use crate::desktop::staging::{BOTTOM, fit_title, stage_panel, stage_top, units};
use bamboo_ui_home::layout::Layout;
use bamboo_ui_instances::rows::CardCounts;
use bamboo_ui_widgets::feedback::{ActionKind, Notice, ProgressAction};
use gpui_kit::prelude::FluentBuilder as _;

/// The content kinds share one tab of the saved state. The strip shows each on its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Page(DetailTab),
    Content(ResourceKind),
}

#[derive(Clone, Copy)]
enum StripAction {
    Launch,
    Progress,
    Retry,
    Running(Option<uuid::Uuid>),
}

struct LaunchStrip {
    action: StripAction,
    note: Option<(String, &'static str, StatusTone)>,
    progress: Option<f32>,
    caption: String,
    blocked: bool,
    glyph: IconName,
}

/// The island column and its content. A narrow page stacks them, with no left column.
fn detail_wings(width: f32, scale: f32, compact: bool) -> Wings {
    let span = width / scale;
    let gutter = if compact {
        compact_gutter(span)
    } else {
        regular_gutter(span)
    };
    let free = span - 2. * gutter;
    let (left, gap) = match () {
        _ if span < BREAKPOINT_DETAIL_WIDTH => (0., 0.),
        _ if compact => {
            let side = free * 0.27;
            let side = side.clamp(MEASURE_DETAIL_SIDE_MIN, MEASURE_DETAIL_SIDE_MAX);
            (side, logical::SPACE_S4)
        }
        _ => {
            let side = free * 0.27;
            let side = side.clamp(MEASURE_DETAIL_COLUMN_MIN, MEASURE_DETAIL_COLUMN_MAX);
            (side, logical::SPACE_S8)
        }
    };

    Wings {
        left: left * scale,
        right: (free - left - gap).max(1.) * scale,
        inset: gutter * scale,
        scale,
    }
}

/// Space above and below both columns.
fn margins(compact: bool) -> (f32, f32) {
    let bottom = if compact { logical::SPACE_S2 } else { BOTTOM };
    (stage_top(compact), bottom)
}

impl AppShell {
    pub(in crate::desktop) fn detail_wings(&self, chrome: Layout) -> Wings {
        detail_wings(
            chrome.width,
            self.appearance.ui_scale(),
            self.appearance.compact,
        )
    }

    pub(in crate::desktop) fn instance_stage(
        &self,
        id: ItemId,
        wings: Wings,
        chrome: Layout,
        page: PageScaffold,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(instance) = self.library.instance(id) else {
            return div().size_full().child(page);
        };
        if wings.left > 0. {
            return self.detail_columns(instance, wings, chrome, page, window, cx);
        }

        let (top, bottom) = margins(true);
        let height = (chrome.height - chrome.header) / wings.scale - top - bottom;
        column()
            .size_full()
            .px(px(wings.inset))
            .pt(units(top))
            .pb(units(bottom))
            .gap(units(logical::SPACE_S2))
            .child(self.detail_head(instance, wings.right / wings.scale, height, window, cx))
            .child(stage_panel(cx).flex_1().min_h_0().child(page))
    }

    /// The island, its name and its actions on the left. Tabs and their content on the right.
    fn detail_columns(
        &self,
        instance: &Instance,
        wings: Wings,
        chrome: Layout,
        page: PageScaffold,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let scale = wings.scale;
        let compact = self.appearance.compact;
        let (top, bottom) = margins(compact);
        let room = (chrome.height - chrome.header) / scale - top - bottom;
        let side = (!self.live_instance_column(instance.id, wings))
            .then(|| self.detail_column(instance, wings, chrome, window, cx));
        let (tabs, page) = self.detail_tabs(instance, wings.right / scale, page, window, cx);
        let panel = column()
            .occlude()
            .absolute()
            .right(px(wings.inset))
            .top(units(top))
            .w(px(wings.right))
            .h(units(room))
            .gap(units(if compact {
                logical::SPACE_S2
            } else {
                logical::SPACE_S4
            }))
            .child(tabs)
            .child(
                stage_panel(cx)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(page),
            );

        div().relative().size_full().children(side).child(panel)
    }

    pub(in crate::desktop) fn live_instance_column(&self, id: ItemId, wings: Wings) -> bool {
        wings.left > 0.
            && self
                .downloads
                .iter()
                .any(|job| job.id == id && job.in_progress())
    }

    pub(in crate::desktop) fn detail_column(
        &self,
        instance: &Instance,
        wings: Wings,
        chrome: Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (top, bottom) = margins(self.appearance.compact);
        let room = (chrome.height - chrome.header) / wings.scale - top - bottom;
        let content = self
            .instance_column(instance, wings, room, window, cx)
            .id("instance-column")
            .size_full()
            .map(crate::design_system::elastic_viewport);

        div()
            .occlude()
            .absolute()
            .left(px(wings.inset))
            .top(units(top))
            .w(px(wings.left))
            .h(units(room))
            .child(content)
    }

    /// Everything the instance holds, then the ways to change and inspect it.
    fn detail_tabs(
        &self,
        instance: &Instance,
        width: f32,
        page: PageScaffold,
        window: &Window,
        cx: &Context<Self>,
    ) -> (impl IntoElement + use<>, Div) {
        use View::{Content, Page};

        let views = [
            Page(DetailTab::Mods),
            Content(ResourceKind::Texture),
            Content(ResourceKind::Shader),
            Content(ResourceKind::Data),
            Content(ResourceKind::World),
            Page(DetailTab::Settings),
            Page(DetailTab::Tools),
            Page(DetailTab::Logs),
        ];
        let label = |view: View| -> gpui_kit::SharedString {
            let (title, count) = match view {
                Page(DetailTab::Mods) => (tr!("模组"), instance.mods.len()),
                Page(DetailTab::Tools) => (tr!("工具"), 0),
                Page(DetailTab::Logs) => (tr!("日志"), 0),
                Page(_) => (tr!("设置"), 0),
                Content(kind) => (kind.label(), instance.content_count(kind)),
            };
            if count == 0 {
                title.into()
            } else {
                format!("{title} {}", CardCounts::display(count)).into()
            }
        };
        let current = match self.detail.tab {
            DetailTab::Content => Content(self.detail.content.kind),
            tab => Page(tab),
        };
        let (strip, body) = self.detail.tabs.pager(
            "instance-view",
            views.map(|view| (view, label(view))),
            current,
            width,
            page,
            window,
            cx,
            cx.listener(|shell, &view, window, cx| match view {
                Page(tab) => shell.set_detail_tab(tab, window, cx),
                Content(kind) => shell.open_content_category(kind, window, cx),
            }),
        );

        let tabs = div()
            .id("instance-views")
            .role(Role::TabList)
            .aria_label(tr!("实例详情"))
            .flex_none()
            .w_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(self.detail.tabs.handle())
            .on_scroll(cx.listener(|view, _, _, _| view.detail.tabs.stop()))
            .child(strip);
        (tabs, body)
    }

    fn instance_column(
        &self,
        instance: &Instance,
        wings: Wings,
        room: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = instance.id;
        let width = wings.left / wings.scale;
        let detail = &self.detail;
        let parent = self.detail_parent();
        let back = Button::back("back-from-instance", parent)
            .track_focus(&detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));

        let loader = match &instance.build {
            Some(build) => format!("{} {build}", instance.loader.label()),
            None => instance.loader.label().to_owned(),
        };
        let icon = detail
            .settings
            .get(&instance.id)
            .filter(|_| detail.tab == DetailTab::Settings)
            .map_or(&instance.icon, |form| &form.icon.selected);
        let changed = *icon != instance.icon;
        let custom = !matches!(icon, crate::desktop::model::InstanceIcon::Auto);
        let entry = self.instance_list.organizer.entries.get(&id);
        let played = Self::library_played(entry.and_then(|entry| entry.played));
        let facts = column()
            .w_full()
            .gap_0()
            .child(
                row()
                    .gap(ui_length(SPACE_S2))
                    .when(custom || changed, |line| {
                        let size = px(logical::ICON_MEDIUM * wings.scale);
                        line.child(instance_icon_mark(instance, icon, size, cx))
                    })
                    .child(
                        TEXT_ACTION
                            .apply(muted(format!("{} · {loader}", instance.version), cx))
                            .min_w_0()
                            .truncate(),
                    ),
            )
            .child(TEXT_LABEL.apply(muted(
                if changed {
                    tr_format!("{label} - 待保存", label = icon.label())
                } else {
                    played
                },
                cx,
            )));

        // A short page gives up the picture before the name or an action.
        let strip = self.launch_strip(id);
        let notice = if strip.note.is_some() {
            f32::from(BUTTON_LARGE + SPACE_S2)
        } else {
            0.
        };
        let (title, actions, least) = if self.appearance.compact {
            (
                TEXT_H1.line_height,
                MEASURE_DETAIL_ACTIONS_COMPACT,
                MEASURE_DETAIL_ART_COMPACT,
            )
        } else {
            (
                TEXT_HERO.line_height,
                MEASURE_DETAIL_ACTIONS,
                MEASURE_DETAIL_ART_MIN,
            )
        };
        let used = f32::from(BUTTON_MEDIUM) + actions + notice;
        let art = (room - used).min(width * 0.94);
        let picture = (art >= least).then(|| {
            div().relative().w_full().h(units(art)).flex_none().child(
                bamboo_ui_home::thumbnail::Thumbnail {
                    card_shadow: true,
                    id: ("detail-island", id).into(),
                    world: crate::desktop::home::landscape(instance),
                    night: crate::desktop::home::night(cx),
                    scale: 1.,
                    shift: 0.,
                },
            )
        });

        column()
            .gap_0()
            .items_start()
            .child(back)
            .children(picture)
            .child(fit_title(
                &instance.name,
                width,
                f32::from(title),
                window,
                cx,
            ))
            .child(facts)
            .child(
                self.instance_launch(instance, width, strip, cx)
                    .w_full()
                    .mt(units(if self.appearance.compact {
                        logical::SPACE_S3
                    } else {
                        logical::SPACE_S5
                    })),
            )
    }

    fn launch_strip(&self, id: ItemId) -> LaunchStrip {
        use bamboo_ui_launch::LaunchState;

        let (label, blocked) = self.launch_state(id);
        let mut strip = LaunchStrip {
            caption: label.to_owned(),
            blocked,
            action: StripAction::Launch,
            note: None,
            progress: None,
            glyph: IconName::Play,
        };
        let session = self.game_launch.session(id);
        if let Some(game) = session.filter(|game| game.state == LaunchState::Running) {
            let elapsed = game.completed_at[crate::minecraft::launch::Phase::Start as usize]
                .map(|start| start.elapsed().as_secs() / 60)
                .filter(|minutes| *minutes > 0);
            strip.note = Some((
                elapsed.map_or_else(
                    || tr!("游戏运行中").to_owned(),
                    |mins| tr_format!("已运行 {} 分钟", mins),
                ),
                tr!("查看日志"),
                StatusTone::Success,
            ));
            #[cfg(not(target_os = "android"))]
            let stop = game.process.as_ref().map(|_| game.record_id);
            #[cfg(target_os = "android")]
            let stop = None;

            strip.action = StripAction::Running(stop);
            strip.blocked = false;
            if stop.is_some() {
                strip.glyph = IconName::CircleX;
                strip.caption = tr!("结束游戏").to_owned();
            } else {
                strip.glyph = IconName::ChevronRight;
                strip.caption = tr!("查看日志").to_owned();
            }
            return strip;
        }
        if session.is_some_and(|s| s.state.is_active()) {
            return strip;
        }

        if let Some(job) = self.downloads.iter().find(|job| job.id == id) {
            if job.in_progress() {
                strip.progress = job.fraction();
                strip.caption = if strip.progress.is_some() {
                    format!("{} {}", tr!("正在安装"), job.percent())
                } else {
                    job.stage().to_owned()
                };
                strip.note = Some((job.rate.label(job.stage()), tr!("查看进度"), job.tone()));
                strip.blocked = true;
                strip.glyph = IconName::Download;
                strip.action = StripAction::Progress;
            } else {
                let message = if job.kind.creates_instance() {
                    tr!("安装未完成")
                } else {
                    tr!("下载失败")
                };
                strip.note = Some((message.into(), tr!("查看错误"), StatusTone::Danger));
                strip.action = StripAction::Retry;
                strip.blocked = self.instance_busy(id);
                strip.caption = tr!("重试安装").to_owned();
                strip.glyph = IconName::RefreshCw;
            }
        } else if session.is_some_and(|session| session.state == LaunchState::Failed) {
            strip.note = Some((
                tr!("上次启动失败").into(),
                tr!("查看错误"),
                StatusTone::Danger,
            ));
            strip.caption = tr!("再次启动").to_owned();
        }
        strip
    }

    fn instance_launch(
        &self,
        instance: &Instance,
        width: f32,
        strip: LaunchStrip,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let id = instance.id;
        let height = f32::from(BUTTON_LARGE);
        let inner = Curve::Pill;

        let LaunchStrip {
            caption,
            blocked,
            action,
            note,
            progress,
            glyph,
        } = strip;
        let banner = note.map(|(text, link, tone)| {
            let ink = tone.color(c);
            let glyph = match tone {
                StatusTone::Danger => IconName::CircleX,
                StatusTone::Warning => IconName::Wrench,
                StatusTone::Success => IconName::Play,
                _ => IconName::Download,
            };
            let icon = if matches!(action, StripAction::Running(_)) {
                gpui_kit::svg()
                    .path("desktop/gamepad.svg")
                    .size(ui_length(ICON_SMALL))
                    .text_color(ink)
                    .into_any_element()
            } else {
                sized_icon(glyph, ICON_SMALL).into_any_element()
            };
            Notice {
                text,
                link,
                ink,
                width,
                inner,
            }
            .button("launch-notice", icon, c)
            .on_click(cx.listener(move |view, _, window, cx| match action {
                StripAction::Retry | StripAction::Progress => view.open_download(id, window, cx),
                StripAction::Running(_) => view.set_detail_tab(DetailTab::Logs, window, cx),
                StripAction::Launch => view.navigate(Route::Launch(id), window, cx),
            }))
        });
        let kind = match action {
            StripAction::Progress => ActionKind::Progress,
            StripAction::Running(Some(_)) => ActionKind::Danger,
            _ => ActionKind::Primary,
        };
        let launch = ProgressAction {
            kind,
            caption,
            glyph,
            progress,
            blocked,
        }
        .button(("detail-launch", id), width, height, inner, c)
        .on_click(cx.listener(move |view, _, window, cx| match action {
            StripAction::Retry => view.retry_download(id, window, cx),
            StripAction::Progress => {}
            #[cfg(not(target_os = "android"))]
            StripAction::Running(Some(record)) => view.stop_instance(
                id,
                record,
                crate::minecraft::launch::process::Stop::Request,
                cx,
            ),
            StripAction::Running(_) => view.set_detail_tab(DetailTab::Logs, window, cx),
            StripAction::Launch => view.launch_game(id, window, cx),
        }));
        let organizer = &self.instance_list.organizer;
        let starred = organizer
            .entries
            .get(&id)
            .is_some_and(|entry| entry.tags.favorite);
        let scale = self.appearance.ui_scale();
        let cell = |id, label, icon, active| {
            bamboo_ui_widgets::action::shortcut(id, label, icon, active, scale, c)
        };
        let favorite = cell(
            "detail-favorite",
            tr!("收藏"),
            bamboo_ui_widgets::action::favorite_icon(starred),
            starred,
        )
        .selected_in_content(starred)
        .state(ButtonState::disabled_if(self.instance_busy(id)))
        .on_click(cx.listener(move |view, _, window, cx| {
            view.edit_tags(id, |tags| tags.favorite = !tags.favorite, window, cx);
        }));
        let folder = cell(
            "open-instance-directory",
            if management::COPY_PATH_ONLY {
                tr!("复制路径")
            } else {
                tr!("文件夹")
            },
            management::path_icon(),
            false,
        )
        .state(ButtonState::disabled_if(
            instance.content_directory().is_none(),
        ))
        .on_click(cx.listener(move |view, _, _, cx| view.open_game_folder(id, cx)));
        let more = cell("instance-overflow", tr!("更多"), IconName::Ellipsis, false);
        let more = super::menu::Trigger::Action(more);
        let more = self.instance_actions(instance, more, cx.weak_entity());
        let actions = [favorite.into_any_element(), folder.into_any_element(), more];

        column()
            .gap(units(logical::SPACE_S2))
            .children(banner)
            .child(launch)
            .child(
                row().w_full().gap_0().children(
                    actions
                        .into_iter()
                        .map(|action| div().flex_1().min_w_0().child(action)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_safe_width_across_breakpoints() {
        for scale in [0.88, 1., 1.5] {
            for span in [360., 500., 583., 584., 740., 839., 840., 960., 1179., 1280.] {
                let compact = span < BREAKPOINT_COMPACT_WIDTH;
                let wings = super::detail_wings(span * scale, scale, compact);
                let grid = Grid::new([span, 360.], compact, false, true, 12);
                assert!((wings.inset / scale - grid.padding).abs() < 0.01);
                assert_eq!(wings.left == 0., span < BREAKPOINT_DETAIL_WIDTH);
                assert!(wings.right / scale >= MEASURE_DETAIL_PANEL_PREFERRED);

                let gap = match () {
                    _ if wings.left == 0. => 0.,
                    _ if compact => logical::SPACE_S4,
                    _ => logical::SPACE_S8,
                };
                assert!((wings.gap(span * scale) / scale - gap).abs() < 0.01);
            }
        }
    }
}
