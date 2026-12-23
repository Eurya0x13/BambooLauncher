use super::*;
use crate::design_system::{FormDialog, scrollable, sized_icon};
use gpui_kit::StyledImage as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Health,
    SafeLaunch,
    Recovery,
    Storage,
    Transfer,
    Organize,
    #[cfg(any(target_os = "linux", windows))]
    Shortcut,
    #[cfg(target_os = "android")]
    Pin,
    #[cfg(target_os = "android")]
    MoveGame,
}

impl Tool {
    const MAINTENANCE: &'static [Self] = &[
        Self::Health,
        Self::SafeLaunch,
        Self::Recovery,
        Self::Storage,
    ];
    const SHARING: &'static [Self] = &[
        Self::Transfer,
        Self::Organize,
        #[cfg(any(target_os = "linux", windows))]
        Self::Shortcut,
        #[cfg(target_os = "android")]
        Self::Pin,
        #[cfg(target_os = "android")]
        Self::MoveGame,
    ];

    pub(super) fn all() -> impl Iterator<Item = Self> {
        Self::MAINTENANCE.iter().chain(Self::SHARING).copied()
    }

    fn description(self) -> &'static str {
        match self {
            Self::Health => tr!("排查启动问题和异常退出"),
            Self::SafeLaunch => tr!("临时停用模组、光影或资源包"),
            Self::Recovery => tr!("创建或还原实例快照"),
            Self::Storage => tr!("分析空间占用并清理文件"),
            Self::Transfer => tr!("在同一网络内发送或接收文件"),
            Self::Organize => tr!("收藏、置顶和分组"),
            #[cfg(any(target_os = "linux", windows))]
            Self::Shortcut => tr!("从桌面直接启动此实例"),
            #[cfg(target_os = "android")]
            Self::Pin => tr!("从桌面直接启动此实例"),
            #[cfg(target_os = "android")]
            Self::MoveGame => tr!("迁移此实例的游戏文件和存档"),
        }
    }

    fn entry(self) -> (&'static str, IconName) {
        match self {
            Self::Health => (tr!("实例健康检查"), IconName::Activity),
            Self::SafeLaunch => (tr!("安全启动"), IconName::ShieldCheck),
            Self::Recovery => (tr!("实例恢复点"), IconName::ArchiveRestore),
            Self::Storage => (tr!("存储管理"), IconName::HardDrive),
            Self::Transfer => (tr!("局域网传输"), IconName::Network),
            Self::Organize => (tr!("实例整理"), IconName::FolderHeart),
            #[cfg(any(target_os = "linux", windows))]
            Self::Shortcut => (tr!("桌面快捷方式"), IconName::Monitor),
            #[cfg(target_os = "android")]
            Self::Pin => (tr!("桌面快捷方式"), IconName::Monitor),
            #[cfg(target_os = "android")]
            Self::MoveGame => (tr!("迁移游戏目录"), IconName::HardDrive),
        }
    }
}

impl AppShell {
    pub(super) fn open_tool(
        &mut self,
        id: ItemId,
        tool: Tool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "android")]
        match tool {
            Tool::Pin => return self.confirm_pin(id, window, cx),
            Tool::MoveGame => {
                return self.confirm_move_game(id, window, cx);
            }
            _ => {}
        }

        self.detail.tool = Some(tool);
        reset_scroll(&self.detail.scroll);

        match tool {
            Tool::SafeLaunch => {
                self.detail.safe_launch.get_or_insert_with(Default::default);
            }
            Tool::Health if self.detail.health.is_none() => self.check_health(id, false, cx),
            Tool::Storage => self.load_tool_storage(id, cx),
            #[cfg(any(target_os = "linux", windows))]
            Tool::Shortcut if self.detail.shortcut.is_none() => self.begin_shortcut(window, cx),
            _ => {}
        }

        self.detail.tool_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn stage_tools(
        &self,
        page: PageScaffold,
        id: ItemId,
        room: f32,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let c = palette(cx);
        let tiles: Vec<_> = Tool::all().enumerate().skip(1).collect();
        let tile = |index: usize, tool: Tool| {
            let (name, glyph) = tool.entry();
            let hint = tool.description();
            Button::animated(("instance-tool", index), name, 200, move |f| {
                column()
                    .w_full()
                    .h(ui_length(px(((room - 318.) / 3.).clamp(104., 185.))))
                    .relative()
                    .top(px(f.depth))
                    .justify_between()
                    .gap(SPACE_S2)
                    .p(SPACE_S4)
                    .bg(c.surface_raised.blend(c.surface_pressed.opacity(f.hover)))
                    .g2(Curve::Panel)
                    .child(
                        row()
                            .justify_between()
                            .text_color(c.accent)
                            .child(sized_icon(glyph, ICON_MEDIUM))
                            .child(
                                div()
                                    .text_color(c.text_muted)
                                    .child(icon(IconName::ChevronRight)),
                            ),
                    )
                    .child(
                        column()
                            .gap_0()
                            .child(TEXT_H3.apply(div().child(name)))
                            .child(TEXT_CAPTION.apply(div().text_color(c.text_muted).child(hint))),
                    )
            })
            .full_width()
            .track_focus(&self.detail.tool_triggers[index])
            .on_click(cx.listener(move |v, _, w, cx| v.open_tool(id, tool, w, cx)))
        };
        let grid = column()
            .gap(SPACE_S3)
            .min_h(ui_length(px(342.)))
            .flex_1()
            .children(tiles.chunks(2).map(|pair| {
                row().items_stretch().flex_1().gap(SPACE_S3).children(
                    pair.iter()
                        .map(|&(i, t)| div().flex_1().min_w_0().child(tile(i, t))),
                )
            }));
        page.track_scroll(&self.detail.tool_list_scroll).body(
            column()
                .w_full()
                .gap(SPACE_S3)
                .child(self.health_summary(id, cx))
                .child(grid),
        )
    }

    pub(super) fn tools_page(
        &self,
        page: PageScaffold,
        id: ItemId,
        layout: WorkspaceLayout,
        spacious: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let colors = palette(cx);
        let stacked = layout.width < px(540.) * self.appearance.ui_scale();

        let height = if layout.compact {
            CONTROL_ANDROID_MIN_TARGET_DP
        } else if spacious {
            px(54.)
        } else {
            px(48.)
        };

        let sharing = Tool::SHARING;

        #[cfg(target_os = "android")]
        let sharing = if self.library.instance(id).is_some_and(|instance| {
            instance.directory.is_some() && instance.shared_directory.is_none()
        }) {
            sharing
        } else {
            sharing.strip_suffix(&[Tool::MoveGame]).unwrap_or(sharing)
        };

        let group = |glyph: IconName, title: &'static str, entries: &[Tool], start: usize| {
            self.detail_tile(!spacious, cx)
                .flex_shrink_0()
                .child(self.detail_section(glyph, title, cx))
                .child(column().gap_0().children(entries.iter().enumerate().map(
                    |(position, &tool)| {
                        let index = start + position;
                        let (name, glyph) = tool.entry();
                        let hint = tool.description();
                        let labels = if stacked {
                            column().gap_0()
                        } else {
                            row().gap(SPACE_S4)
                        }
                        .flex_1()
                        .min_w_0()
                        .child(
                            TEXT_LABEL.apply(
                                div()
                                    .when(!stacked, |name| {
                                        name.w(ui_length(px(116.))).flex_shrink_0()
                                    })
                                    .child(name),
                            ),
                        )
                        .child(TEXT_CAPTION.apply(muted(hint, cx).min_w_0()));
                        let content = row()
                            .w_full()
                            .gap(SPACE_S3)
                            .child(self.tile_icon(glyph, !spacious, cx))
                            .child(labels)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(colors.text_muted)
                                    .child(icon(IconName::ChevronRight)),
                            );

                        column()
                            .flex_shrink_0()
                            .when(position > 0, |r| {
                                r.border_t(STROKE_DIVIDER)
                                    .border_color(self.appearance.workspace_divider(cx))
                            })
                            .child(
                                Button::with_content(
                                    ("instance-tool", index),
                                    format!("{name} - {hint}"),
                                    content,
                                )
                                .tile()
                                .full_width()
                                .variant(ButtonVariant::Ghost)
                                .padding(SPACE_S1, SPACE_S1)
                                .fill_height(height)
                                .track_focus(&self.detail.tool_triggers[index])
                                .map(|button| {
                                    #[cfg(target_os = "android")]
                                    let button = button.state(ButtonState::disabled_if(
                                        tool == Tool::MoveGame && self.instance_busy(id),
                                    ));
                                    button
                                })
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.open_tool(id, tool, window, cx);
                                    },
                                )),
                            )
                    },
                )))
        };

        let list = column()
            .gap(SPACE_S6)
            .flex_shrink_0()
            .child(group(
                IconName::Wrench,
                tr!("实例维护"),
                Tool::MAINTENANCE,
                0,
            ))
            .child(group(
                IconName::Share2,
                tr!("管理与共享"),
                sharing,
                Tool::MAINTENANCE.len(),
            ));

        page.track_scroll(&self.detail.tool_list_scroll).body(list)
    }

    pub(in crate::desktop) fn dismiss_tool(&mut self) {
        self.detail.tool = None;

        // Dropping the transfer panel also stops advertising a LAN share.
        self.detail.lan = None;
        reset_scroll(&self.detail.lan_scroll);
    }

    pub(in crate::desktop) fn has_tool_dialog(&self) -> bool {
        matches!(self.route, Route::Detail(_)) && self.detail.tool.is_some()
    }

    pub(in crate::desktop) fn close_tool_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_tool_dialog() {
            return false;
        }

        self.close_tool(window, cx);
        true
    }

    fn close_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tool) = self.detail.tool {
            self.dismiss_tool();

            if let Some(index) = Tool::all().position(|entry| entry == tool) {
                self.detail.tool_triggers[index].focus(window, cx);
            }

            cx.notify();
        }
    }

    pub(in crate::desktop) fn tool_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let tool = self.detail.tool?;
        let Route::Detail(id) = self.route else {
            return None;
        };

        if self.detail.tab != DetailTab::Tools || self.overlay.is_some() {
            return None;
        }

        let instance = self.library.instance(id)?;
        let viewport = window.viewport_size();
        let compact =
            viewport.height < COMPACT_HEADER_HEIGHT || viewport.width < COMPACT_HEADER_WIDTH;
        let (title, glyph) = tool.entry();
        let panel = match tool {
            Tool::Health => self.health_panel(id, cx),
            Tool::SafeLaunch => self.safe_launch_panel(id, cx),
            Tool::Recovery => self.recovery_panel(id, cx),
            Tool::Storage => self.storage_panel(id, cx),
            Tool::Transfer => self.lan_panel(instance, compact, cx),
            Tool::Organize => self.organization_panel(id, cx),
            #[cfg(any(target_os = "linux", windows))]
            Tool::Shortcut => self.shortcut_panel(id, cx),
            #[cfg(target_os = "android")]
            Tool::Pin | Tool::MoveGame => return None,
        };

        let scroll = if tool == Tool::Transfer {
            &self.detail.lan_scroll
        } else {
            &self.detail.scroll
        };

        let body = if compact
            && tool == Tool::Transfer
            && let Some(image) = self.detail.lan.as_ref().and_then(lan::Panel::pairing_image)
        {
            row()
                .min_h_0()
                .h((viewport.height - px(124.)).max(px(80.)))
                .gap(SPACE_S2)
                .child(
                    gpui_kit::img(image)
                        .w(relative(0.35))
                        .max_w(px(168.))
                        .h_full()
                        .object_fit(gpui_kit::ObjectFit::Contain)
                        .flex_shrink_0(),
                )
                .child(
                    scrollable("lan-share-controls", scroll, panel)
                        .flex_1()
                        .h_full(),
                )
                .into_any_element()
        } else {
            // Let the scroll viewport include the focus ring without moving the fields.
            let ring = STROKE_FOCUS + STROKE_FOCUS_OFFSET;

            div()
                .id(("tool-dialog-body", tool as usize))
                .min_h_0()
                .m(-ring)
                .p(ring)
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(panel)
                .into_any_element()
        };

        let owner = cx.weak_entity();

        Some(
            FormDialog::new(title, &self.detail.tool_focus)
                .leading(Some(
                    div().text_color(palette(cx).accent).child(icon(glyph)),
                ))
                .trailing(
                    row()
                        .gap(SPACE_S1)
                        .children((tool == Tool::Health).then(|| self.health_refresh(id, cx)))
                        .children((tool == Tool::Storage).then(|| self.storage_refresh(id, cx)))
                        .child(
                            Button::icon_only("close-instance-tool", tr!("关闭"), IconName::Close)
                                .variant(ButtonVariant::Ghost)
                                .on_click(
                                    cx.listener(|view, _, window, cx| view.close_tool(window, cx)),
                                ),
                        ),
                )
                .render(
                    body,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| view.close_tool(window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }
}
