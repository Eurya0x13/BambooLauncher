use super::*;
use crate::design_system::{Divider, FormBody, FormDialog, scrollable};
use bamboo_ui_widgets::{list::ListRow, settings::SettingRow};
use gpui_kit::StyledImage as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Health,
    SafeLaunch,
    Recovery,
    Storage,
    Transfer,
    WebDav,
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
        Self::WebDav,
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
            Self::WebDav => tr!("通过 WebDAV 双向同步世界"),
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
            Self::WebDav => (tr!("WebDAV 存档同步"), IconName::ArchiveRestore),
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

/// The form owns scrolling and focus. Primary actions stay outside its scroll viewport.
pub(super) struct ToolPanel {
    pub(super) body: Div,
    footer: Option<Div>,
    loading: Option<&'static str>,
}

impl ToolPanel {
    pub(super) fn new(body: Div) -> Self {
        Self {
            body,
            footer: None,
            loading: None,
        }
    }

    pub(super) fn waiting(label: &'static str) -> Self {
        Self {
            loading: Some(label),
            ..Self::new(div())
        }
    }

    pub(super) fn footer(mut self, actions: Div) -> Self {
        self.footer = Some(actions);
        self
    }

    pub(super) fn action(self, button: Button) -> Self {
        self.footer(row().justify_end().child(button))
    }
}

impl AppShell {
    pub(super) fn open_lan_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Instances || self.has_tool_dialog() {
            return;
        }

        self.begin_tool(Tool::Transfer, cx);
        self.open_lan(false, window, cx);
        self.detail.tool_focus.focus(window, cx);
    }

    fn begin_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.detail.tool = Some(tool);
        self.detail.tool_closing = false;
        // A fresh identity also isolates a newly opened copy of the same tool.
        self.detail.tool_focus = cx.focus_handle().tab_stop(false);
        reset_scroll(&self.detail.scroll);
    }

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

        self.begin_tool(tool, cx);

        match tool {
            Tool::SafeLaunch => {
                self.detail.safe_launch.get_or_insert_with(Default::default);
            }
            Tool::Health if self.detail.health.is_none() => self.check_health(id, false, cx),
            Tool::Recovery if self.detail.recovery.is_none() => self.load_recovery(id, window, cx),
            Tool::WebDav => self.open_webdav(window, cx),
            Tool::Storage => self.load_tool_storage(id, cx),
            #[cfg(any(target_os = "linux", windows))]
            Tool::Shortcut => self.begin_shortcut(id, window, cx),
            _ => {}
        }

        self.detail.tool_focus.focus(window, cx);
        cx.notify();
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

    pub(super) fn tool_list(
        &self,
        page: PageScaffold,
        id: ItemId,
        cx: &Context<Self>,
    ) -> PageScaffold {
        // Keep indices stable when a platform hides one of the available tools.
        let tools = Tool::all().enumerate();
        #[cfg(target_os = "android")]
        let tools = tools.filter(|(_, tool)| self.offers_tool(id, *tool));
        let rows = tools.map(|(index, tool)| self.tool_row(id, index, tool, cx));
        page.track_scroll(&self.detail.tool_list_scroll)
            .body(ListRow::group(rows, cx).with_symbols().build())
    }

    pub(in crate::desktop) fn dismiss_tool(&mut self) {
        self.detail.tool = None;
        self.detail.tool_closing = false;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(draft) = &mut self.detail.shortcut {
            draft.cancel_suggestions();
        }

        // Dropping the transfer panel also stops advertising a LAN share.
        self.detail.lan = None;
        reset_scroll(&self.detail.lan_scroll);
    }

    pub(in crate::desktop) fn has_tool_dialog(&self) -> bool {
        match self.route {
            Route::Detail(_) => self.detail.tool.is_some(),
            Route::Instances => self.detail.tool == Some(Tool::Transfer),
            _ => false,
        }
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
        let Some(tool) = self.detail.tool else { return };
        // Never extend the lifetime of an advertised LAN share.
        if tool == Tool::Transfer || cx.reduce_motion() || window.is_a11y_active() {
            return self.finish_tool(window, cx);
        }
        if !self.detail.tool_closing {
            self.detail.tool_closing = true;
            #[cfg(any(target_os = "linux", windows))]
            if let Some(draft) = &mut self.detail.shortcut {
                draft.cancel_suggestions();
            }
            self.detail.tool_focus.focus(window, cx);
            cx.notify();
        }
    }

    fn finish_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tool) = self.detail.tool {
            self.dismiss_tool();

            if self.route == Route::Instances {
                self.instance_list.create_focus.focus(window, cx);
            } else if let Some(index) = Tool::all().position(|entry| entry == tool) {
                self.detail.tool_triggers[index].focus(window, cx);
            }

            cx.notify();
        }
    }

    pub(in crate::desktop) fn tool_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let tool = self.detail.tool?;
        if self.overlay.is_some() {
            return None;
        }

        let compact = self.appearance.compact;
        let (title, glyph) = tool.entry();
        let mut trailing = row().gap(ui_length(SPACE_S1));
        let ToolPanel {
            body: panel,
            footer,
            loading,
        } = match self.route {
            Route::Instances if tool == Tool::Transfer => self.lan_panel(None, compact, window, cx),
            Route::Detail(id) if self.detail.tab == DetailTab::Tools => {
                let instance = self.library.instance(id)?;
                match tool {
                    Tool::Health => {
                        trailing = trailing.child(self.health_refresh(id, cx));
                        self.health_panel(id, cx)
                    }
                    Tool::SafeLaunch => self.safe_launch_panel(id, cx),
                    Tool::Recovery => {
                        trailing = trailing.child(self.recovery_refresh(id, cx));
                        self.recovery_panel(id, cx)
                    }
                    Tool::Storage => {
                        trailing = trailing.child(self.storage_refresh(id, cx));
                        self.storage_panel(id, cx)
                    }
                    Tool::Transfer | Tool::WebDav => {
                        self.lan_panel(Some(instance), compact, window, cx)
                    }
                    Tool::Organize => self.organization_panel(id, cx),
                    #[cfg(any(target_os = "linux", windows))]
                    Tool::Shortcut => self.shortcut_panel(id, cx),
                    #[cfg(target_os = "android")]
                    Tool::Pin | Tool::MoveGame => return None,
                }
            }
            _ => return None,
        };

        let scroll = if matches!(tool, Tool::Transfer | Tool::WebDav) {
            &self.detail.lan_scroll
        } else {
            &self.detail.scroll
        };

        let mut dialog = FormDialog::new(title, &self.detail.tool_focus);
        if self.detail.tool_closing {
            let owner = cx.weak_entity();
            let focus = self.detail.tool_focus.clone();
            dialog = dialog.closing(move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.detail.tool_closing
                        && view.detail.tool_focus == focus
                        && view.detail.tool == Some(tool)
                        && view.has_tool_dialog()
                    {
                        view.finish_tool(window, cx);
                    }
                });
            });
        }
        if let Some(actions) = footer {
            dialog = dialog.footer(
                column()
                    .gap(ui_length(SPACE_S2))
                    .child(Divider::Inline)
                    .child(actions),
            );
        }
        let initial_height = match tool {
            Tool::Recovery => Some(METRIC_SETTINGS_ROW_SUPPORTING * 2.),
            Tool::Storage
                if matches!(
                    self.detail.storage,
                    Some(storage::Page::Ready(_) | storage::Page::Working(_))
                ) =>
            {
                Some(METRIC_SETTINGS_ROW * 5. + METRIC_SETTINGS_ROW_SUPPORTING)
            }
            Tool::Health
                if matches!(
                    self.detail.health,
                    Some(health::State::Running(..) | health::State::Ready(_))
                ) =>
            {
                Some(METRIC_SETTINGS_ROW_SUPPORTING * 6. + BUTTON_MEDIUM + SPACE_S6 * 2.)
            }
            _ => None,
        };
        if let Some(height) = initial_height {
            dialog = dialog.fit_height(height);
        }
        let (dialog, body) = if compact
            && tool == Tool::Transfer
            && let Some(image) = self.detail.lan.as_ref().and_then(lan::Panel::pairing_image)
        {
            // Let the dialog deduct its actual title, footer and safe insets.
            let height = METRIC_LAN_CODE + BUTTON_MEDIUM * 2. + SPACE_S6 * 2. + SPACE_S4 * 2.;
            let dialog = dialog.reserve_size(gpui_kit::size(LAYOUT_DIALOG_WIDTH, height));
            let body = row()
                .min_h_0()
                .flex_1()
                .h_full()
                .gap(ui_length(SPACE_S2))
                .child(
                    gpui_kit::img(image)
                        .w(relative(0.35))
                        .max_w(ui_length(METRIC_TOOL_LABEL))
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

        let body = loading.map_or(FormBody::Content(body), FormBody::Loading);
        let owner = cx.weak_entity();

        let transferring = matches!(tool, Tool::Transfer | Tool::WebDav)
            && self
                .detail
                .lan
                .as_ref()
                .is_some_and(lan::Panel::transferring);
        if !transferring {
            trailing = trailing.child(
                Button::icon_only("close-instance-tool", tr!("关闭"), IconName::Close)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|view, _, window, cx| view.close_tool(window, cx))),
            );
        }
        Some(
            dialog
                .leading(Some(SettingRow::icon_tile(glyph, palette(cx))))
                .trailing(trailing)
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
