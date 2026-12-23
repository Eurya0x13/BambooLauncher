//! On a roomy desktop window the instance stands beside its own landscape.
//! The left column launches and picks a section. The right panel edits it.
use super::*;
use crate::design_system::{play_icon, sized_icon};
use crate::desktop::home::Wings;
use crate::desktop::settings::game::graphics_api_label;
use crate::desktop::staging::{BOTTOM, GAP, TOP, face, figure, fit_title, stage_panel, units};
use crate::desktop::widgets::kind_icon;
use crate::minecraft::settings::MemoryMode;
use bamboo_ui_home::layout::Layout;
use gpui_kit::{FontWeight, MouseButton, Pixels};

const CONFIG_MIN: f32 = 128.;
const CONFIG_MAX: f32 = 220.;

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
    const BACK: f32 = 28.;
    const TAGS: f32 = 26.;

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

    fn used(self) -> f32 {
        let head = Self::BACK + self.title + Self::TAGS + self.launch + self.gap * 2. + GAP;
        head + self.main + self.small * 2. + self.line + GAP * 4.
    }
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
                .text_size(units(14.))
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
                .py(px(3.))
                .bg(colors.surface_pressed.opacity(0.85))
                .g2(Curve::Chip)
                .text_size(units(12.))
                .line_height(units(16.))
                .child(text)
        };
        let tags = row()
            .gap(SPACE_S2)
            .h(units(Column::TAGS))
            .overflow_hidden()
            .child(tag(instance.version.clone()))
            .child(tag(loader))
            .child(self.instance_status(instance, cx).min_w_0().truncate());

        let jobs = [
            self.instance_download_button(id, cx),
            self.launch_error_button(id, cx),
        ];
        let has_jobs = jobs.iter().any(Option::is_some);
        let extra = if has_jobs { 36. + GAP } else { 0. };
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
                self.instance_launch(instance, width, size.launch, cx)
                    .mt(units(size.gap)),
            )
            .children(has_jobs.then(|| {
                row()
                    .gap(SPACE_S2)
                    .mt(units(GAP))
                    .children(jobs.into_iter().flatten())
            }))
            .child(
                self.section_tiles(instance, width, size, cx)
                    .mt(units(size.gap)),
            )
            .child(
                self.configuration_tile(instance, width, rest, size.line, cx)
                    .mt(units(GAP)),
            )
    }

    fn instance_launch(
        &self,
        instance: &Instance,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let id = instance.id;
        let (label, blocked) = self.launch_state(id);
        let main = width - (height + GAP) * 2.;
        let launch = Button::animated("detail-launch", label, 320, move |f| {
            let fill = if blocked {
                c.surface_disabled
            } else {
                c.accent.blend(c.accent_hover.opacity(f.hover))
            };

            row()
                .relative()
                .top(px(f.depth))
                .justify_center()
                .gap(SPACE_S3)
                .w(units(main))
                .h(units(height))
                .bg(fill)
                .g2(Curve::Panel)
                .text_size(units(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if blocked {
                    c.text_disabled
                } else {
                    c.on_accent
                })
                .child(play_icon())
                .child(label)
        })
        .state(ButtonState::disabled_if(blocked))
        .on_click(cx.listener(move |view, _, window, cx| view.launch_game(id, window, cx)));
        let square = |id: &'static str, label: &'static str, glyph, enabled: bool| {
            face(id, label, (height, height), false, cx, move |ink, _| {
                row()
                    .justify_center()
                    .text_color(ink.opacity(if enabled { 1. } else { 0.4 }))
                    .child(sized_icon(glyph, ICON_MEDIUM))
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
        let ready = instance.directory.is_some() && !self.instance_busy(id);
        let more = square(
            "instance-overflow",
            tr!("更多操作"),
            IconName::Ellipsis,
            ready,
        );

        row()
            .gap(units(GAP))
            .child(launch)
            .child(open)
            .child(self.instance_actions(instance, more, cx.weak_entity(), MouseButton::Left))
    }

    fn section_tiles(
        &self,
        instance: &Instance,
        width: f32,
        size: Column,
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
            move |ink, _| {
                let badge = (updates != 0).then(|| {
                    row()
                        .gap(SPACE_S1)
                        .px(SPACE_S2)
                        .py(px(3.))
                        .bg(c.warning_fill)
                        .g2(Curve::Chip)
                        .text_color(c.on_warning)
                        .text_size(units(12.))
                        .line_height(units(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sized_icon(IconName::ArrowUp, ICON_INLINE))
                        .child(tr_format!("{count} 个更新", count = updates))
                });
                let label = div()
                    .text_size(units(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("模组"));
                let glyph = div()
                    .text_color(ink)
                    .child(sized_icon(IconName::Puzzle, px(26.)));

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
                    move |ink, dim| {
                        let tone = if count == 0 { dim } else { ink };
                        let total = figure(count.to_string(), 24.).text_color(tone);
                        let glyph = div()
                            .text_color(dim)
                            .child(sized_icon(kind_icon(kind), ICON_MEDIUM));
                        let label = div()
                            .min_w_0()
                            .truncate()
                            .text_size(units(15.))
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

        let third = (width - 8.) / 3.;
        let bar = row()
            .gap_0()
            .p(units(4.))
            .w(units(width))
            .h(units(size.line))
            .bg(c.surface.opacity(0.9))
            .g2(Curve::Panel)
            .children(
                [
                    (DetailTab::Settings, tr!("设置"), IconName::Settings2),
                    (DetailTab::Tools, tr!("工具"), IconName::Wrench),
                    (DetailTab::Logs, tr!("日志"), IconName::ScrollText),
                ]
                .map(|(target, label, glyph)| {
                    let active = tab == target;

                    Button::animated(
                        ("instance-section", target as usize),
                        label,
                        200,
                        move |f| {
                            let fill = if active {
                                c.text
                            } else {
                                c.surface_hover.opacity(f.hover)
                            };

                            row()
                                .relative()
                                .top(px(f.depth))
                                .justify_center()
                                .gap(SPACE_S2)
                                .w(units(third))
                                .h(units(size.line - 8.))
                                .bg(fill)
                                .g2(Curve::Control)
                                .text_size(units(15.))
                                .text_color(if active { c.canvas } else { c.text })
                                .child(sized_icon(glyph, ICON_SMALL))
                                .child(label)
                        },
                    )
                    .selected_in_content(active)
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
                move |_, dim| {
                    let head = row()
                        .justify_between()
                        .child(
                            div()
                                .text_size(units(15.))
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
                                .text_size(units(14.))
                                .child(div().flex_shrink_0().text_color(dim).child(name))
                                .child(div().min_w_0().truncate().child(value))
                        }))
                },
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.set_detail_tab(DetailTab::Overview, window, cx)
            })),
        )
    }

    pub(in crate::desktop) fn instance_panel(
        &self,
        id: ItemId,
        wings: Wings,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let tab = self.detail.tab;
        let title = match tab {
            DetailTab::Overview => tr!("运行配置"),
            DetailTab::Mods => tr!("模组"),
            DetailTab::Content => self.detail.content.kind.label(),
            DetailTab::Tools => tr!("工具"),
            DetailTab::Logs => tr!("日志"),
            DetailTab::Settings => tr!("设置"),
        };
        let page = PageScaffold::new(("instance-panel", id), title, px(22.))
            .header_padding(px(18.), SPACE_S3)
            .body_bottom(SPACE_S4)
            .track_scroll(&self.detail.scroll);
        let Some(instance) = self.library.instance(id) else {
            return page;
        };
        let layout = WorkspaceLayout {
            compact: false,
            short: false,
            width: Pixels::from(wings.right),
        };

        match tab {
            DetailTab::Overview => page.body(self.instance_overview(instance, true, true, cx)),
            DetailTab::Mods => self.mods_panel(page, instance, wings, cx),
            DetailTab::Content => self.content_page(page, instance, false, cx),
            DetailTab::Tools => self.tools_page(page, id, layout, false, cx),
            DetailTab::Logs => self.instance_logs(page, id, true, false, cx),
            DetailTab::Settings => page
                .body(self.instance_settings(instance, true, cx))
                .footer(
                    row()
                        .justify_end()
                        .child(self.save_settings_button(instance, cx)),
                ),
        }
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
