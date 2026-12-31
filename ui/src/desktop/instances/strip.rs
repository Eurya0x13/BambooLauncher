//! One launch bar for the library selection and the open instance.
//! All measurements here use logical units until the GPUI layout boundary.
use super::organize::{Filter, Tags};
use super::rows::Section;
use super::*;
use crate::design_system::{
    Divider,
    content::{
        crossfade,
        text::{InlineText, blur_text_in_place},
    },
};
use crate::desktop::home::{self, LaunchSize};
use crate::desktop::staging::{line_width, units};
use crate::desktop::widgets::menu;
use bamboo_ui_badges::InstanceMark;
use bamboo_ui_widgets::action::favorite_icon;
use bamboo_ui_widgets::feedback::{ActionKind, ProgressAction, full_text_hint};
use gpui_kit::{AnyElement, FontWeight};

#[derive(Clone, Copy)]
enum StripAction {
    Launch,
    Progress,
    Retry,
    Running(Option<uuid::Uuid>),
}

struct LaunchStrip {
    action: StripAction,
    note: Option<(InlineText, &'static str, StatusTone)>,
    progress: Option<f32>,
    caption: String,
    blocked: bool,
    glyph: IconName,
}

pub(super) fn folder_label() -> &'static str {
    if management::COPY_PATH_ONLY {
        tr!("复制路径")
    } else {
        tr!("文件夹")
    }
}

impl AppShell {
    pub(super) fn instance_strip(
        &self,
        item: &Instance,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = item.id;
        let detail = self.route == Route::Detail(id);
        let scale = self.appearance.ui_scale();
        let mut size = LaunchSize::standard(self.appearance.compact, scale);
        let gap = logical::SPACE_S4;
        let tight = detail
            && width
                < (size.main + size.side) / scale + logical::CONTROL_TOUCH_MIN_TARGET + 3. * gap;
        if tight {
            let mut style = window.text_style();
            style.font_weight = FontWeight::MEDIUM;
            let text = line_width(tr!("启动游戏"), TEXT_ACTION.size * scale, &style, window);
            size.main = LaunchSize::toolbar((text / scale).ceil(), scale).main;
        }

        let launch_width = (size.main + size.side) / scale;
        let available = width - launch_width - gap;
        let edges = 2. * gap + 1. / window.scale_factor() / scale;
        let shortcuts = self.strip_shortcuts(item, available - edges, window, cx);
        let room = available - shortcuts.as_ref().map_or(0., |(_, width)| edges + width);
        let icon = if detail {
            CONTROL_TOUCH_MIN_TARGET
        } else {
            BUTTON_SMALL
        };
        let show_icon = room >= MEASURE_ISLAND_MIN + f32::from(icon + SPACE_S3);
        let mut state = detail.then(|| self.launch_strip(id));
        let note = state.as_mut().and_then(|state| state.note.take());
        let link = note.as_ref().map(|(_, link, _)| *link);
        let identity = self.strip_identity(item, show_icon, note, window, cx);
        let identity = if detail && link.is_none() {
            identity.into_any_element()
        } else {
            let action = state.as_ref().map(|state| state.action);
            Button::with_content(
                "selected-details",
                link.unwrap_or(tr!("实例详情")),
                identity,
            )
            .fixed_action()
            .variant(ButtonVariant::Ghost)
            .padding(SPACE_S2, SPACE_S0)
            .full_width()
            .on_click(cx.listener(move |view, _, window, cx| match action {
                None => view.open_detail(id, window, cx),
                Some(StripAction::Progress | StripAction::Retry) => {
                    view.open_download(id, window, cx)
                }
                Some(StripAction::Running(_)) => view.set_detail_tab(DetailTab::Logs, window, cx),
                Some(StripAction::Launch) => view.navigate(Route::Launch(id), window, cx),
            }))
            .into_any_element()
        };
        let launch = match state {
            Some(state) if state.blocked || link.is_some() => {
                self.strip_status_button(id, launch_width, state, cx)
            }
            _ => self.launch_control(size, id, cx),
        };

        if tight {
            // Keep the split control together. The identity and overflow menu stay reachable.
            let actions_width =
                launch_width + logical::SPACE_S1 + logical::CONTROL_TOUCH_MIN_TARGET;
            let controls = row()
                .id("detail-narrow-actions")
                .w_full()
                .overflow_x_scroll()
                .gap(ui_length(SPACE_S1))
                .child(launch)
                .children(shortcuts.map(|(buttons, _)| buttons))
                .child(
                    div()
                        .w(units(MEASURE_ISLAND_MIN))
                        .ml(units((width - actions_width).max(0.)))
                        .flex_none()
                        .child(identity),
                );

            return div().w_full().min_w_0().child(controls);
        }

        row()
            .w_full()
            .gap(units(gap))
            .child(div().flex_1().min_w_0().child(identity))
            .when_some(shortcuts, |row, (shortcuts, _)| {
                row.child(shortcuts).child(Divider::Vertical)
            })
            .child(launch)
    }

    fn strip_identity(
        &self,
        item: &Instance,
        show_icon: bool,
        note: Option<(InlineText, &'static str, StatusTone)>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let colors = home::palette(cx);
        let scale = self.appearance.ui_scale();
        let id = item.id;
        let detail = self.route == Route::Detail(id);
        let entry = self.instance_list.organizer.entries.get(&id);
        let icon = self
            .detail
            .settings
            .get(&id)
            .filter(|_| detail && self.detail.tab == DetailTab::Settings)
            .map_or(&item.icon, |form| &form.icon.selected);
        let state = self
            .game_launch
            .status(id)
            .or_else(|| self.instance_install_state(id));
        let (summary, state) = if let Some((text, link, tone)) = note {
            (text, Some((link, tone)))
        } else {
            let played = if icon != &item.icon {
                tr_format!("{label} - 待保存", label = icon.label())
            } else {
                Self::library_played(entry.and_then(|entry| entry.played))
            };
            let loader = match &item.build {
                Some(build) if detail => format!("{} {build}", item.loader.label()),
                _ => item.loader.label().to_owned(),
            };
            let fields = InlineText::new("strip-summary")
                .field("version", item.version.clone())
                .fixed(" · ")
                .field("loader", loader)
                .fixed(" · ")
                .field("played", played);
            (fields, state)
        };
        let subtitle = TEXT_LABEL
            .apply(row())
            .gap(SPACE_S2 * scale)
            .whitespace_nowrap()
            .text_color(colors.text_muted)
            .child(div().min_w_0().child(summary))
            .children(state.map(|(label, tone)| status(label, tone, cx).flex_none()));
        let name = row()
            .gap(SPACE_S1 * scale)
            .min_w_0()
            .text_color(colors.text)
            .child(
                TEXT_H3
                    .apply(div())
                    .id("selected-instance")
                    .role(Role::Heading)
                    .aria_level(2)
                    .tooltip(full_text_hint(item.name.clone()))
                    .min_w_0()
                    .truncate()
                    .child(blur_text_in_place("strip-name", item.name.clone())),
            )
            .when(!detail, |line| {
                line.child(
                    div()
                        .flex_none()
                        .text_color(colors.text_muted)
                        .child(crate::design_system::inline_icon(IconName::ArrowUpRight)),
                )
            });
        let label = column()
            .flex_1()
            .min_w_0()
            .gap_0()
            .child(name)
            .child(subtitle);
        let icon = show_icon.then(|| {
            let size = BUTTON_SMALL * scale;
            if detail && icon == &item.icon {
                let art = ui_length(CONTROL_TOUCH_MIN_TARGET);
                return div()
                    .relative()
                    .flex_none()
                    .size(art)
                    .child(bamboo_ui_home::thumbnail::Thumbnail {
                        card_shadow: false,
                        id: ("detail-island", id).into(),
                        world: home::landscape(item),
                        night: home::night(cx),
                        scale: 1.,
                        shift: 0.,
                    })
                    .into_any_element();
            }
            let mark = InstanceMark::resolve(item, icon);
            crossfade("strip-icon", mark.clone(), mark, window, cx)
                .render(|source, _| {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(source.render(size, cx))
                })
                .size(size)
                .flex_none()
                .into_any_element()
        });
        row()
            .w_full()
            .min_w_0()
            .gap(SPACE_S3 * scale)
            .children(icon)
            .child(label)
    }

    fn strip_shortcuts(
        &self,
        item: &Instance,
        available: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<(Div, f32)> {
        let id = item.id;
        let detail = self.route == Route::Detail(id);
        let scale = self.appearance.ui_scale();
        let path = folder_label();
        let library = [tr!("模组"), tr!("世界存档"), path, tr!("收藏"), tr!("分组")];
        let actions = [tr!("收藏"), path, tr!("更多")];
        let labels = if detail {
            actions.as_slice()
        } else {
            library.as_slice()
        };
        let target = f32::from(CONTROL_TOUCH_MIN_TARGET);
        let gaps = logical::SPACE_S1 * (labels.len() - 1) as f32;
        let icons = target * labels.len() as f32 + gaps;
        let budget = available - MEASURE_ISLAND_MIN;
        if icons > budget && !detail {
            return None;
        }
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let measure = |label: &str| {
            let text = line_width(label, TEXT_ACTION.size * scale, &style, window) / scale;
            let edges = f32::from(ICON_INLINE + SPACE_S2 * 3. + STROKE_CONTROL * 2.);
            (text.ceil() + edges).max(target)
        };
        let full = labels.iter().copied().map(measure).sum::<f32>() + gaps;
        let labeled = full <= budget;
        let width = if labeled { full } else { icons };
        let organizer = &self.instance_list.organizer;
        let starred = organizer
            .entries
            .get(&id)
            .is_some_and(|entry| entry.tags.favorite);
        let action_state = self.instance_action_state(id, false);
        let cell = |id: &'static str, label: &'static str, icon| {
            let button = if labeled {
                Button::labeled_icon(id, label, icon).padding(SPACE_S2, SPACE_S1)
            } else {
                Button::icon_only(id, label, icon)
            };
            button
                .fixed_action()
                .variant(ButtonVariant::Ghost)
                .min_width(CONTROL_TOUCH_MIN_TARGET)
                .fill_height(CONTROL_TOUCH_MIN_TARGET)
        };
        let bar = row().flex_none().gap(ui_length(SPACE_S1));
        let folder = cell("selected-folder", path, management::path_icon())
            .state(ButtonState::disabled_if(item.content_directory().is_none()))
            .on_click(cx.listener(move |view, _, _, cx| view.open_game_folder(id, cx)));
        let favorite = cell("selected-favorite", tr!("收藏"), favorite_icon(starred))
            .selected_in_content(starred)
            .state(action_state)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.edit_tags(id, |tags| tags.favorite = !tags.favorite, window, cx);
            }));

        if detail {
            let more = cell("instance-overflow", tr!("更多"), IconName::Ellipsis);
            let bounds = gpui_kit::size(px(available.max(target)), CONTROL_TOUCH_MIN_TARGET);
            let collapsed = icons + MEASURE_ISLAND_COMPACT_MIN > available;
            let trigger = super::menu::Trigger::Group {
                button: more,
                bounds,
                collapsed,
            };
            let more = self.instance_actions(item, trigger, cx.weak_entity());
            if collapsed {
                return Some((bar.child(more), target));
            }
            return Some((bar.child(favorite).child(folder).child(more), width));
        }

        let section = |name, label, icon, section| {
            cell(name, label, icon).on_click(cx.listener(move |view, _, window, cx| {
                view.open_library_section(id, section, window, cx);
            }))
        };
        let mods = section("selected-mods", library[0], IconName::Puzzle, Section::Mods);
        let saves = section(
            "selected-saves",
            library[1],
            IconName::Globe,
            Section::Saves,
        );
        let group = cell("selected-group", library[4], IconName::Layers).state(
            if organizer.saving.is_some() {
                ButtonState::Disabled
            } else {
                action_state
            },
        );
        let bar = bar
            .child(mods)
            .child(saves)
            .child(folder)
            .child(favorite)
            .child(self.group_picker(id, group, cx));
        Some((bar, width))
    }

    /// Existing groups apply at once. A new name needs the form of the detail page.
    fn group_picker(&self, id: ItemId, trigger: Button, cx: &Context<Self>) -> AnyElement {
        let organizer = &self.instance_list.organizer;
        let current = organizer
            .entries
            .get(&id)
            .map(|entry| entry.tags.group.clone())
            .unwrap_or_default();
        let groups = organizer
            .groups
            .iter()
            .filter_map(|choice| match &choice.value {
                Filter::Group(name) => Some(Choice::new(Some(name.clone()), name.clone())),
                _ => None,
            });
        let choices: Vec<_> = std::iter::once(Choice::new(Some(String::new()), tr!("未分组")))
            .chain(groups)
            .chain([Choice::new(None, tr!("自定义分组"))])
            .collect();

        menu::attach_choices_with(
            "selected-group-menu",
            move |_| trigger,
            tr!("分组"),
            choices,
            Some(current),
            menu::Presentation::Icons(|choice| {
                choice
                    .value
                    .is_none()
                    .then_some(menu::Mark::Glyph(IconName::Pencil))
            }),
            cx.listener(move |view, name: &Option<String>, window, cx| {
                if let Some(name) = name {
                    let group = name.clone();
                    let change = move |tags: &mut Tags| tags.group = group;
                    view.edit_tags(id, change, window, cx);
                } else {
                    view.show_detail(id, Route::Instances, DetailTab::Tools, window, cx);
                    view.open_tool(id, tools::Tool::Organize, window, cx);
                }
            }),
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
                    || InlineText::new("strip-session").fixed(tr!("游戏运行中")),
                    |mins| {
                        InlineText::new("strip-session").number_in(
                            "minutes",
                            tr_format!("已运行 {} 分钟", mins),
                            mins,
                        )
                    },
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
                let mut note = InlineText::new("strip-transfer").field("stage", job.stage());
                if let Some(rate) = job.rate.current() {
                    note = note.fixed(" · ").quantity(
                        "rate",
                        bamboo_ui_downloads::speed_label(rate),
                        rate.round() as u64,
                    );
                }
                strip.note = Some((note, tr!("查看进度"), job.tone()));
                strip.blocked = true;
                strip.glyph = IconName::Download;
                strip.action = StripAction::Progress;
            } else {
                let message = if job.kind.creates_instance() {
                    tr!("安装未完成")
                } else {
                    tr!("下载失败")
                };
                strip.note = Some((
                    InlineText::new("strip-error").field("message", message),
                    tr!("查看错误"),
                    StatusTone::Danger,
                ));
                strip.action = StripAction::Retry;
                strip.blocked = self.instance_busy(id);
                strip.caption = tr!("重试安装").to_owned();
                strip.glyph = IconName::RefreshCw;
            }
        } else if session.is_some_and(|session| session.state == LaunchState::Failed) {
            strip.note = Some((
                InlineText::new("strip-error").field("message", tr!("上次启动失败")),
                tr!("查看错误"),
                StatusTone::Danger,
            ));
            strip.caption = tr!("再次启动").to_owned();
        }
        strip
    }

    fn strip_status_button(
        &self,
        id: ItemId,
        width: f32,
        state: LaunchStrip,
        cx: &Context<Self>,
    ) -> Div {
        let action = state.action;
        let kind = match action {
            StripAction::Progress => ActionKind::Progress,
            StripAction::Running(Some(_)) => ActionKind::Danger,
            _ => ActionKind::Primary,
        };
        let launch = ProgressAction {
            kind,
            caption: state.caption,
            glyph: state.glyph,
            progress: state.progress,
            blocked: state.blocked,
        }
        .button(("detail-launch", id), width, palette(cx))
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
        div().w(units(width)).flex_none().child(launch)
    }
}
