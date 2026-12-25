use super::*;
use crate::design_system::sized_icon;
use crate::design_system::{FormDialog, scrollable};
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
            #[cfg(not(target_os = "android"))]
            Tool::Recovery if self.detail.recovery.is_none() => self.load_recovery(id, window, cx),
            Tool::Storage => self.load_tool_storage(id, cx),
            #[cfg(any(target_os = "linux", windows))]
            Tool::Shortcut if self.detail.shortcut.is_none() => self.begin_shortcut(window, cx),
            _ => {}
        }

        self.detail.tool_focus.focus(window, cx);
        cx.notify();
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn stage_tools(
        &self,
        page: PageScaffold,
        id: ItemId,
        room: f32,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let height = ((room - 364.) / 3.).clamp(100., 126.);
        page.track_scroll(&self.detail.tool_list_scroll).body(
            column()
                .w_full()
                .gap(SPACE_S3)
                .child(self.health_summary(id, cx))
                .child(self.tool_grid(id, true, height, 2, cx)),
        )
    }

    fn tool_grid(
        &self,
        id: ItemId,
        summary: bool,
        height: f32,
        columns: usize,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let mobile = cfg!(target_os = "android");
        let gap = if mobile { px(6.) } else { SPACE_S3 };
        let surface = if mobile {
            c.control_surface()
        } else {
            c.floating_surface()
                .opacity(self.appearance.workspace_surface_opacity())
        };
        let tile = |index: usize, tool: Tool| {
            let (name, glyph) = tool.entry();
            let hint = tool.description();
            let active = self.detail.tool == Some(tool);
            let fill = if active { c.surface_selected } else { surface };
            let label = format!("{name} - {hint}");
            let button = Button::animated(("instance-tool", index), label, 160, move |f| {
                column()
                    .w_full()
                    .min_h(ui_length(px(height)))
                    .relative()
                    .top(px(f.icon_depth))
                    .justify_center()
                    .gap(if mobile { SPACE_S1 } else { SPACE_S2 })
                    .px(if mobile { SPACE_COMPACT } else { SPACE_S4 })
                    .py(if mobile {
                        px(6.)
                    } else if summary {
                        SPACE_S4
                    } else {
                        SPACE_S3
                    })
                    .bg(c.state_layer(fill, f.hover, f.depth))
                    .when(!mobile, |card| {
                        card.rounded(RADIUS_PANEL).shadow(detail_shadow(c))
                    })
                    .g2(Curve::Panel)
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .child(
                                div()
                                    .text_color(c.accent)
                                    .child(sized_icon(glyph, ICON_MEDIUM)),
                            )
                            .child(
                                TEXT_ACTION
                                    .apply(div().flex_1().min_w_0().child(name))
                                    .when(mobile, |title| {
                                        title.text_size(ui_length(TEXT_LABEL.size))
                                    }),
                            )
                            .child(
                                div()
                                    .relative()
                                    .left(px(3. * f.hover - f.depth))
                                    .text_color(c.text_muted.blend(c.accent.opacity(f.hover)))
                                    .child(sized_icon(IconName::ChevronRight, ICON_SMALL)),
                            ),
                    )
                    .child(
                        TEXT_CAPTION
                            .apply(div().text_color(c.text_muted).child(hint))
                            .when(mobile, |hint| hint.text_size(ui_length(TEXT_MICRO.size))),
                    )
            })
            .focus_inside(Curve::Panel);

            self.tool_trigger(button, id, index, tool, cx)
        };

        let tiles = Tool::all().enumerate().skip(usize::from(summary));
        #[cfg(target_os = "android")]
        let tiles = tiles.filter(|(_, tool)| self.offers_tool(id, *tool));
        let tiles: Vec<_> = tiles.collect();
        column()
            .gap(ui_length(gap))
            .children(tiles.chunks(columns).map(|pair| {
                row().items_stretch().gap(ui_length(gap)).children(
                    pair.iter()
                        .map(|&(i, t)| div().flex_1().min_w_0().child(tile(i, t))),
                )
            }))
    }

    /// The tiles and the phone rows open a tool, and regain focus from it, the same way.
    fn tool_trigger(
        &self,
        button: Button,
        id: ItemId,
        index: usize,
        tool: Tool,
        cx: &Context<Self>,
    ) -> Button {
        let button = button
            .full_width()
            .track_focus(&self.detail.tool_triggers[index]);
        #[cfg(target_os = "android")]
        let button = button.state(ButtonState::disabled_if(
            tool == Tool::MoveGame && self.instance_busy(id),
        ));

        button.on_click(cx.listener(move |v, _, w, cx| v.open_tool(id, tool, w, cx)))
    }

    #[cfg(target_os = "android")]
    fn offers_tool(&self, id: ItemId, tool: Tool) -> bool {
        tool != Tool::MoveGame
            || self.library.instance(id).is_some_and(|instance| {
                instance.directory.is_some() && instance.shared_directory.is_none()
            })
    }

    /// The tools beside the scene, as rows in the width of the settings form.
    #[cfg(target_os = "android")]
    pub(super) fn tool_list(
        &self,
        page: PageScaffold,
        id: ItemId,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let c = palette(cx);
        let rows = Tool::all()
            .enumerate()
            .filter(|(_, tool)| self.offers_tool(id, *tool))
            .map(|(index, tool)| {
                let (name, glyph) = tool.entry();
                let hint = tool.description();
                let active = self.detail.tool == Some(tool);
                let label = format!("{name} - {hint}");
                let button = Button::animated(("instance-tool", index), label, 180, move |f| {
                    // Translated hints may take a second line, so the row has no fixed height.
                    let text = column()
                        .gap_0()
                        .child(TEXT_LABEL.apply(div().child(name)))
                        .child(TEXT_CAPTION.apply(div().text_color(c.text_muted).child(hint)));

                    Self::stage_row(c, f, active, Some(glyph), text, IconName::ChevronRight)
                })
                .focus_inside(Curve::Control);

                self.tool_trigger(button, id, index, tool, cx)
            });

        page.track_scroll(&self.detail.tool_list_scroll).body(
            div()
                .pt(ui_length(SPACE_S1))
                .child(self.stage_rows(rows, cx)),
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
        let mobile = cfg!(target_os = "android");
        let width = f32::from(layout.width) / self.appearance.ui_scale();
        let columns = if width >= if mobile { 388. } else { 540. } {
            2
        } else {
            1
        };
        let height = if mobile {
            52.
        } else if spacious {
            108.
        } else {
            80.
        };

        page.track_scroll(&self.detail.tool_list_scroll)
            .body(self.tool_grid(id, false, height, columns, cx))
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
        let scale = if cfg!(target_os = "android") {
            1.
        } else {
            self.appearance.ui_scale()
        };
        let compact = viewport.height < COMPACT_HEADER_HEIGHT * scale
            || viewport.width < COMPACT_HEADER_WIDTH * scale;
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
                        .max_w(METRIC_TOOL_LABEL)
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
        #[cfg(not(target_os = "android"))]
        let recovery = (tool == Tool::Recovery).then(|| self.recovery_refresh(id, cx));
        #[cfg(target_os = "android")]
        let recovery = None::<Button>;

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
                        .children(recovery)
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
