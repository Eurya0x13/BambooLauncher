//! On a roomy desktop window the instance stands beside its own landscape.
//! The left column launches and picks a section. The right panel edits it.
use super::*;
use crate::design_system::{action_glyph, animated_icon, sized_icon, tokens::inline_label_lift};
use crate::desktop::home::Wings;
use crate::desktop::settings::game::graphics_api_label;
use crate::desktop::staging::stage_hover;
use crate::desktop::staging::{
    BOTTOM, GAP, TOP, face, figure, fit_title, icon_duration, icon_ink, stage_panel, units,
};
use crate::desktop::widgets::kind_icon;
use crate::minecraft::settings::MemoryMode;
use bamboo_ui_home::layout::Layout;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{FontWeight, MouseButton};

const LAUNCH_PAD: f32 = logical::SPACE_TIGHT;
const CONFIG_MIN: f32 = MEASURE_CONFIG_MIN;
const CONFIG_MAX: f32 = MEASURE_CONFIG_MAX;

/// Heights share one budget, so the column ends level with the panel.
#[derive(Clone, Copy)]
struct Column {
    title: f32,
    launch: f32,
    main: f32,
    small: f32,
    line: f32,
    gap: f32,
    short: bool,
}

impl Column {
    const BACK: f32 = MEASURE_BACK_ROW;
    const TAGS: f32 = MEASURE_TAGS_ROW;

    fn new(room: f32) -> Self {
        if room < 750. {
            Self {
                title: 46.,
                launch: 52.,
                main: 76.,
                small: 56.,
                line: 46.,
                gap: 14.,
                short: true,
            }
        } else {
            Self {
                title: 60.,
                launch: 60.,
                main: 112.,
                small: 88.,
                line: 56.,
                gap: 22.,
                short: false,
            }
        }
    }

    fn section_height(self) -> f32 {
        f32::from(BUTTON_MEDIUM + SPACE_S1 * 2.)
    }

    fn used(self) -> f32 {
        let head = Self::BACK + self.title + Self::TAGS + self.launch + self.gap * 2. + GAP;
        head + self.main + self.small * 2. + self.section_height() + GAP * 4.
    }
}

#[derive(Clone, Copy)]
enum StripAction {
    Launch,
    Progress,
    Retry,
    Repair,
    Stop(uuid::Uuid),
}

struct LaunchStrip {
    action: StripAction,
    note: Option<(String, &'static str, StatusTone)>,
    progress: Option<f32>,
    caption: String,
    blocked: bool,
    glyph: IconName,
}

fn tile_glyph(
    name: IconName,
    side: gpui_kit::Pixels,
    motion: crate::design_system::ButtonMotion,
) -> gpui_kit::AnyElement {
    action_glyph(name, ui_length(side), motion)
}

impl AppShell {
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
        let room = (chrome.height - chrome.header) / wings.scale - TOP - BOTTOM;
        let column = self.instance_column(instance, wings, room, window, cx);
        let gap = wings.gap(chrome.width);

        let side = div().absolute().inset_0().child(
            div()
                .id("instance-column")
                // An unclaimed click on the terrain requests the panorama.
                .occlude()
                .absolute()
                .left(px(wings.inset))
                .top(units(TOP))
                .w(px(wings.left))
                .h(units(room))
                .overflow_y_scroll()
                .child(column),
        );
        let lens = div()
            .absolute()
            .left(px(wings.inset + wings.left))
            .bottom(units(BOTTOM))
            .w(px(gap))
            .flex()
            .justify_center()
            .opacity(self.entry(cx))
            .child(self.scene_lens(id, cx));
        let panel = div().absolute().inset_0().child(
            stage_panel(cx)
                .absolute()
                .right(px(wings.inset))
                .top(units(TOP))
                .w(px(wings.right))
                .h(units(room))
                .child(page),
        );

        div()
            .relative()
            .size_full()
            .child(self.enter_from(side, -1., cx))
            .child(lens)
            .child(self.enter_from(panel, 1., cx))
    }

    fn instance_column(
        &self,
        instance: &Instance,
        wings: Wings,
        room: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let colors = palette(cx);
        let id = instance.id;
        let width = wings.left / wings.scale;
        let mut size = Column::new(room);
        let detail = &self.detail;
        let parent = match detail.origin {
            Route::Settings => tr!("游戏目录"),
            Route::Instances => tr!("全部实例"),
            origin => origin.title(),
        };
        let back = Button::animated("back-from-instance", parent, 240, move |f| {
            row()
                .gap(SPACE_S2)
                .h(units(Column::BACK))
                .text_size(ui_length(TEXT_BODY.size))
                .text_color(colors.text_muted.blend(colors.text.opacity(f.tint)))
                .child(
                    div()
                        .relative()
                        .left(px(-3. * f.hover))
                        .child(sized_icon(IconName::ArrowLeft, ICON_SMALL)),
                )
                .child(parent)
        })
        .track_focus(&detail.back_focus)
        .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));

        let loader = match &instance.build {
            Some(build) => format!("{} {build}", instance.loader.label()),
            None => instance.loader.label().to_owned(),
        };
        let tag = |text: String| {
            div()
                .flex_shrink_0()
                .px(SPACE_S2)
                .py(SPACE_S1)
                .bg(colors.surface_pressed.opacity(0.85))
                .g2(Curve::Chip)
                .text_size(ui_length(TEXT_CAPTION.size))
                .line_height(ui_length(TEXT_CAPTION.line_height))
                .child(text)
        };
        let icon = detail
            .settings
            .get(&instance.id)
            .filter(|_| detail.tab == DetailTab::Settings)
            .map_or(&instance.icon, |form| &form.icon.selected);
        let changed = *icon != instance.icon;
        let custom = !matches!(icon, crate::desktop::model::InstanceIcon::Auto);
        let tags = row()
            .gap(SPACE_S2)
            .h(units(Column::TAGS))
            .overflow_hidden()
            .when(custom || changed, |tags| {
                tags.child(instance_icon_mark(
                    instance,
                    icon,
                    false,
                    px(24. * wings.scale),
                    cx,
                ))
            })
            .child(tag(instance.version.clone()))
            .child(tag(loader))
            .when(changed, |tags| {
                let label = tr_format!("{label} - 待保存", label = icon.label());
                tags.child(TEXT_CAPTION.apply(muted(label, cx).min_w_0().truncate()))
            });

        let strip = self.launch_strip(id);
        let has_jobs = strip.note.is_some();
        let extra = if has_jobs { 40. + LAUNCH_PAD } else { 0. };
        size.launch += 4.;
        if has_jobs && !size.short {
            size.main -= 24.;
        }
        let rest = room - size.used() - extra - GAP;

        column()
            .gap_0()
            .w_full()
            .items_start()
            .child(back)
            .child(fit_title(&instance.name, width, size.title, window, cx))
            .child(tags.mt(units(GAP)))
            .child(
                self.instance_launch(instance, width, size.launch, strip, window, cx)
                    .mt(units(size.gap)),
            )
            .child(
                self.section_tiles(instance, width, size, window, cx)
                    .mt(units(size.gap)),
            )
            .child(
                self.configuration_tile(instance, width, rest, size.line, cx)
                    .mt(units(GAP)),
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
            strip.action = StripAction::Stop(game.record_id);
            strip.glyph = IconName::CircleX;
            strip.caption = tr!("结束游戏").to_owned();
            strip.blocked = game.process.is_none();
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
        } else if self.needs_file_repair(id) {
            strip.note = Some((
                tr!("游戏文件不完整").into(),
                tr!("查看"),
                StatusTone::Warning,
            ));
            strip.caption = tr!("修复并启动").to_owned();
            strip.glyph = IconName::Wrench;
            strip.action = StripAction::Repair;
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
        height: f32,
        strip: LaunchStrip,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let id = instance.id;
        let height = height - 2. * LAUNCH_PAD;
        let main = width - 4. * LAUNCH_PAD - height * 2.;
        let inner = Curve::PanelInset(units(LAUNCH_PAD).to_pixels(window.rem_size()));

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
            Button::animated(
                "launch-notice",
                format!("{text} · {link}"),
                180,
                move |f| {
                    row()
                        .w(units(width - 2. * LAUNCH_PAD))
                        .h(ui_length(METRIC_SECTION_HEADER))
                        .px(SPACE_S3)
                        .gap(SPACE_S2)
                        .bg(ink.opacity(0.09 + 0.08 * f.hover))
                        .g2(inner)
                        .text_size(ui_length(TEXT_LABEL.size))
                        .text_color(ink)
                        .when_else(
                            matches!(action, StripAction::Stop(_)),
                            |r| {
                                r.child(
                                    gpui_kit::svg()
                                        .path("desktop/gamepad.svg")
                                        .size(ui_length(ICON_SMALL))
                                        .text_color(ink),
                                )
                            },
                            |r| r.child(sized_icon(glyph, ICON_SMALL)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(c.text)
                                .child(text),
                        )
                        .child(link)
                        .child(sized_icon(IconName::ChevronRight, ICON_SMALL))
                },
            )
            .on_click(cx.listener(move |view, _, window, cx| match action {
                StripAction::Retry | StripAction::Progress => view.open_download(id, window, cx),
                StripAction::Repair => view.open_tool(id, tools::Tool::Health, window, cx),
                StripAction::Stop(_) => view.set_detail_tab(DetailTab::Logs, window, cx),
                StripAction::Launch => view.navigate(Route::Launch(id), window, cx),
            }))
        });
        let launch = Button::animated("detail-launch", caption.clone(), 220, move |f| {
            let (fill, ink) = match action {
                StripAction::Progress => (c.accent.opacity(0.12), c.accent),
                StripAction::Stop(_) => (c.danger.opacity(0.09 + 0.09 * f.hover), c.danger),
                _ if blocked => (c.surface_disabled, c.text_disabled),
                _ => (c.accent.blend(c.accent_hover.opacity(f.hover)), c.on_accent),
            };
            row()
                .relative()
                .top(px(f.depth))
                .justify_center()
                .gap(SPACE_S2)
                .w(units(main))
                .h(units(height))
                .bg(fill)
                .g2(inner)
                .overflow_hidden()
                .text_size(ui_length(TEXT_CARD_TITLE.size))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .children(progress.map(|fraction| {
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative(fraction.clamp(0., 1.)))
                        .overflow_hidden()
                        .child(
                            div()
                                .flex_none()
                                .w(units(main))
                                .h_full()
                                .bg(c.accent.opacity(0.25))
                                .g2(inner),
                        )
                }))
                .child(sized_icon(glyph, ICON_MEDIUM))
                .child(caption)
        })
        .state(ButtonState::disabled_if(blocked))
        .on_click(cx.listener(move |view, _, window, cx| match action {
            StripAction::Retry => view.retry_download(id, window, cx),
            StripAction::Progress => {}
            StripAction::Stop(record) => view.stop_instance(
                id,
                record,
                crate::minecraft::launch::process::Stop::Request,
                cx,
            ),
            StripAction::Repair | StripAction::Launch => view.launch_game(id, window, cx),
        }));
        let square = |id: &'static str, label: &'static str, glyph, enabled: bool| {
            Button::animated(id, label, icon_duration(180), move |f| {
                let ink = if !enabled {
                    c.text_disabled
                } else {
                    icon_ink(c, f.hover)
                };

                row()
                    .size(units(height))
                    .justify_center()
                    .bg(c.surface_raised.blend(stage_hover(c, f.hover)))
                    .g2(inner)
                    .text_color(ink)
                    .child(animated_icon(glyph, ICON_MEDIUM, f))
            })
            .state(ButtonState::disabled_if(!enabled))
        };
        let folder = instance.content_directory().map(|path| path.join("game"));
        let open = square(
            "open-instance-directory",
            tr!("打开目录"),
            IconName::FolderOpen,
            folder.is_some(),
        )
        .on_click(cx.listener(move |view, _, _, cx| {
            let Some(path) = folder.as_deref().filter(|path| path.is_dir()) else {
                view.notify_error(tr!("目录不可用，请重新扫描。"), cx);
                return;
            };
            cx.open_with_system(path);
        }));
        let more = square(
            "instance-overflow",
            tr!("更多操作"),
            IconName::Ellipsis,
            true,
        );

        column()
            .p(units(LAUNCH_PAD))
            .gap(units(LAUNCH_PAD))
            .bg(c.surface)
            .g2(Curve::Panel)
            .rounded(RADIUS_PANEL)
            .shadow_sm()
            .children(banner)
            .child(
                row()
                    .gap(units(LAUNCH_PAD))
                    .child(launch)
                    .child(open)
                    .child(self.instance_actions(
                        instance,
                        more,
                        cx.weak_entity(),
                        MouseButton::Left,
                    )),
            )
    }

    fn section_tiles(
        &self,
        instance: &Instance,
        width: f32,
        size: Column,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let tab = self.detail.tab;
        let half = (width - GAP) * 0.5;
        let count = instance.mods.len();
        let updates = instance.available_mod_updates();
        let short = size.short;
        let snug = size.main < 100.;
        let mods = face(
            "overview-mods",
            format!("{} · {count}", tr!("模组")),
            (width, size.main),
            tab == DetailTab::Mods,
            cx,
            move |ink, _, motion| {
                let badge = (updates != 0).then(|| {
                    row()
                        .gap(SPACE_S1)
                        .px(SPACE_S2)
                        .py(SPACE_S1)
                        .bg(c.warning_fill)
                        .g2(Curve::Chip)
                        .text_color(c.on_warning)
                        .text_size(ui_length(TEXT_CAPTION.size))
                        .line_height(ui_length(TEXT_CAPTION.line_height))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sized_icon(IconName::ArrowUp, ICON_INLINE))
                        .child(tr_format!("{count} 个更新", count = updates))
                });
                let label = div()
                    .text_size(ui_length(TEXT_CARD_TITLE.size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("模组"));
                let glyph =
                    div()
                        .text_color(ink)
                        .child(tile_glyph(IconName::Puzzle, px(26.), motion));

                if short {
                    return row()
                        .px(SPACE_S4)
                        .gap(SPACE_S3)
                        .child(glyph)
                        .child(label)
                        .child(div().flex_1())
                        .children(badge)
                        .child(figure(count.to_string(), 30.));
                }

                column()
                    .justify_between()
                    .gap_0()
                    .px(SPACE_S4)
                    .py(if snug { SPACE_S2 } else { SPACE_S4 })
                    .child(
                        row()
                            .items_start()
                            .justify_between()
                            .child(glyph)
                            .child(figure(count.to_string(), 36.)),
                    )
                    .child(row().justify_between().child(label).children(badge))
            },
        )
        .on_click(
            cx.listener(|view, _, window, cx| view.set_detail_tab(DetailTab::Mods, window, cx)),
        );

        let current = (tab == DetailTab::Content).then_some(self.detail.content.kind);
        let grid = ResourceKind::CONTENT.chunks(2).map(|pair| {
            row().gap(units(GAP)).children(pair.iter().map(|&kind| {
                let (count, _) = instance.content_summary(kind);
                let title = kind.label();

                face(
                    ("overview-content", kind as usize),
                    format!("{title} · {count}"),
                    (half, size.small),
                    current == Some(kind),
                    cx,
                    move |ink, dim, motion| {
                        let tone = if count == 0 { dim } else { ink };
                        let compact = short;
                        let total = figure(count.to_string(), if compact { 20. } else { 24. })
                            .flex_shrink_0()
                            .text_color(tone);
                        let glyph = div().text_color(dim).child(tile_glyph(
                            kind_icon(kind),
                            ICON_MEDIUM,
                            motion,
                        ));
                        let label = div()
                            .min_w_0()
                            .when_else(
                                compact,
                                |el| {
                                    el.text_size(ui_length(TEXT_BODY.size))
                                        .line_height(ui_length(TEXT_CAPTION.line_height))
                                        .whitespace_normal()
                                        .line_clamp(2)
                                },
                                |el| el.truncate().text_size(ui_length(TEXT_ACTION.size)),
                            )
                            .font_weight(FontWeight::MEDIUM)
                            .child(title);

                        if short {
                            return row()
                                .px(SPACE_S3)
                                .gap(SPACE_S2)
                                .child(glyph)
                                .child(label.flex_1())
                                .child(total);
                        }

                        column()
                            .justify_between()
                            .px(SPACE_S4)
                            .py(SPACE_S3)
                            .child(
                                row()
                                    .items_start()
                                    .justify_between()
                                    .child(glyph)
                                    .child(total),
                            )
                            .child(label)
                    },
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_content_category(kind, window, cx);
                }))
            }))
        });

        let pad = f32::from(SPACE_S1);
        let inset = units(pad).to_pixels(window.rem_size());
        let gap = pad;
        let height = size.section_height();
        let items = [
            (DetailTab::Settings, tr!("设置"), IconName::Settings2),
            (DetailTab::Tools, tr!("工具"), IconName::Wrench),
            (DetailTab::Logs, tr!("日志"), IconName::ScrollText),
        ];
        let widths = {
            let scale = f32::from(window.rem_size()) / 16.;
            let mut style = window.text_style();
            style.font_weight = FontWeight::MEDIUM;
            let content = items.each_ref().map(|(_, label, _)| {
                let text =
                    crate::desktop::staging::line_width(label, px(15. * scale), &style, window);
                (text / scale).round() + f32::from(ICON_INLINE + SPACE_S2)
            });
            // Share the spare width as padding, keeping longer translations intact.
            let spare = width - 2. * (pad + gap) - content.iter().sum::<f32>();
            let padding = (spare / 3.).clamp(0., f32::from(BUTTON_DESKTOP_PADDING) * 2.);
            content.map(|w| w + padding)
        };
        let mut end = pad;
        let slots = widths.map(|w| {
            let left = end;
            end += w + gap;
            [left, w]
        });
        let bar_width = end - gap + pad;
        let goal = items
            .iter()
            .position(|item| item.0 == tab)
            .map(|i| slots[i]);
        let frame = self.detail.section_marker.frame(goal, inset, window, cx);
        let marker = div()
            .absolute()
            .top(units(pad))
            .left(units(frame.left))
            .w(units(frame.width))
            .h(units(height - 2. * pad))
            .bg(c.text)
            .g2(frame.curve);
        let bar = row()
            .relative()
            .gap(units(gap))
            .p(units(pad))
            .ml(units((width - bar_width) * 0.5))
            .w(units(bar_width))
            .h(units(height))
            .bg(c.surface)
            .g2(Curve::Panel)
            .child(marker)
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (target, label, glyph))| {
                        let active = tab == target;
                        let bounds = slots[i];

                        frame
                            .button(
                                ("instance-section", target as usize),
                                label,
                                bounds,
                                active,
                                c,
                                move |motion| {
                                    let depth = motion.icon_depth;
                                    let icon = action_glyph(glyph, ui_length(ICON_INLINE), motion);

                                    row()
                                        .justify_center()
                                        .w(units(bounds[1]))
                                        .h(units(height - 2. * pad))
                                        .text_size(ui_length(TEXT_ACTION.size))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(
                                            row()
                                                .relative()
                                                .top(px(depth))
                                                .gap(ui_length(SPACE_S2))
                                                .child(icon)
                                                .child(
                                                    div()
                                                        .relative()
                                                        .top(units(-15. * inline_label_lift(label)))
                                                        .child(label),
                                                ),
                                        )
                                },
                            )
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.set_detail_tab(target, window, cx)
                            }))
                    }),
            );

        column()
            .gap(units(GAP))
            .child(mods)
            .children(grid)
            .child(bar)
    }

    fn configuration_tile(
        &self,
        instance: &Instance,
        width: f32,
        rest: f32,
        line: f32,
        cx: &Context<Self>,
    ) -> Div {
        let active = self.detail.tab == DetailTab::Overview;
        let full = rest >= CONFIG_MIN;
        let height = if full { rest.min(CONFIG_MAX) } else { line };
        let game = instance.options.resolve(&self.game_settings.saved.game);
        let memory = match game.memory.mode {
            MemoryMode::Auto => tr!("自动分配").to_owned(),
            MemoryMode::Manual => format!("{} MiB", game.memory.limit_mib),
        };
        let rows = [
            (
                "Java",
                self.game_settings
                    .java_label(&game.java, instance.required_java()),
            ),
            (tr!("内存"), memory),
            (tr!("图形 API"), graphics_api_label(game.api).to_owned()),
        ];
        let title = tr!("运行配置");

        div().child(
            face(
                "instance-configuration",
                title,
                (width, height),
                active,
                cx,
                move |_, dim, _| {
                    let head = row()
                        .justify_between()
                        .child(
                            div()
                                .text_size(ui_length(TEXT_ACTION.size))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_color(dim)
                                .child(sized_icon(IconName::ChevronRight, ICON_SMALL)),
                        );

                    if !full {
                        return head.px(SPACE_S4);
                    }

                    column()
                        .justify_between()
                        .px(SPACE_S4)
                        .py(SPACE_S3)
                        .child(head)
                        .children(rows.map(|(name, value)| {
                            row()
                                .justify_between()
                                .gap(SPACE_S3)
                                .text_size(ui_length(TEXT_BODY.size))
                                .child(div().flex_shrink_0().text_color(dim).child(name))
                                .child(div().min_w_0().truncate().child(value))
                        }))
                },
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.set_detail_tab(DetailTab::Settings, window, cx)
            })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_fits_the_room_it_was_sized_for() {
        assert!(Column::new(750.).used() + GAP + 56. <= 750.);
        assert!(Column::new(535.).used() + GAP + 46. <= 555.);
    }
}
