use super::*;
use crate::design_system::{FormDialog, scrollable};
use bamboo_ui_widgets::list::ListRow;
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
            Tool::Recovery if self.detail.recovery.is_none() => self.load_recovery(id, window, cx),
            Tool::Storage => self.load_tool_storage(id, cx),
            #[cfg(any(target_os = "linux", windows))]
            Tool::Shortcut if self.detail.shortcut.is_none() => self.begin_shortcut(window, cx),
            _ => {}
        }

        self.detail.tool_focus.focus(window, cx);
        cx.notify();
    }

    /// The health check keeps its own card. The other tools follow as two grouped lists.
    pub(super) fn stage_tools(
        &self,
        page: PageScaffold,
        id: ItemId,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let group = |first: usize, tools: &'static [Tool]| {
            let rows = tools.iter().copied().enumerate();
            #[cfg(target_os = "android")]
            let rows = rows.filter(|(_, tool)| self.offers_tool(id, *tool));
            let rows = rows.map(|(index, tool)| self.tool_row(id, first + index, tool, cx));

            ListRow::group(rows, cx).with_symbols().build()
        };

        page.track_scroll(&self.detail.tool_list_scroll).body(
            column()
                .w_full()
                .gap(ui_length(SPACE_S3))
                .child(self.health_summary(id, cx))
                .child(group(1, &Tool::MAINTENANCE[1..]))
                .child(group(Tool::MAINTENANCE.len(), Tool::SHARING)),
        )
    }

    /// `index` is the position in `Tool::all`, which also owns the focus handles.
    fn tool_row(&self, id: ItemId, index: usize, tool: Tool, cx: &Context<Self>) -> Button {
        let c = palette(cx);
        let (name, glyph) = tool.entry();
        let hint = tool.description();
        let active = self.detail.tool == Some(tool);
        let text = ListRow::navigation_labels(name, hint, cx);
        let button = ListRow::navigation(
            ("instance-tool", index),
            format!("{name} - {hint}"),
            active,
            Some(glyph),
            text,
            c,
        );

        self.tool_trigger(button, id, index, tool, cx)
    }

    /// Desktop and compact rows open a tool, and regain focus from it, the same way.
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
    pub(super) fn tool_list(
        &self,
        page: PageScaffold,
        id: ItemId,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let rows = Tool::all().enumerate();
        #[cfg(target_os = "android")]
        let rows = rows.filter(|(_, tool)| self.offers_tool(id, *tool));
        let rows = rows.map(|(index, tool)| self.tool_row(id, index, tool, cx));

        page.track_scroll(&self.detail.tool_list_scroll).body(
            div()
                .pt(ui_length(SPACE_S1))
                .child(ListRow::group(rows, cx).with_symbols().build()),
        )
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
        let compact = self.appearance.compact;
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

        let dialog = FormDialog::new(title, &self.detail.tool_focus);
        let (dialog, body) = if compact
            && tool == Tool::Transfer
            && let Some(image) = self.detail.lan.as_ref().and_then(lan::Panel::pairing_image)
        {
            let body = row()
                .min_h_0()
                .h((viewport.height - px(124.)).max(px(80.)))
                .gap(ui_length(SPACE_S2))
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
                .into_any_element();
            (dialog, body)
        } else {
            let body = panel.id(("tool-dialog-body", tool as usize)).flex_none();
            (dialog.track_scroll(scroll), body.into_any_element())
        };

        let owner = cx.weak_entity();

        Some(
            dialog
                .leading(Some(
                    div().text_color(palette(cx).accent_ink).child(icon(glyph)),
                ))
                .trailing(
                    row()
                        .gap(ui_length(SPACE_S1))
                        .children((tool == Tool::Health).then(|| self.health_refresh(id, cx)))
                        .children((tool == Tool::Storage).then(|| self.storage_refresh(id, cx)))
                        .children((tool == Tool::Recovery).then(|| self.recovery_refresh(id, cx)))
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
