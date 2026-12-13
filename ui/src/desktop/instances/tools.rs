use super::*;
use crate::design_system::scrollable;
use gpui_kit::StyledImage as _;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Health,
    SafeLaunch,
    Recovery,
    Storage,
    Transfer,
    Organize,
    #[cfg(any(target_os = "linux", windows))]
    Shortcut,
    #[cfg(target_os = "android")]
    Device,
}

impl Tool {
    const ALL: &'static [Self] = &[
        Self::Health,
        Self::SafeLaunch,
        Self::Recovery,
        Self::Storage,
        Self::Transfer,
        Self::Organize,
        #[cfg(any(target_os = "linux", windows))]
        Self::Shortcut,
        #[cfg(target_os = "android")]
        Self::Device,
    ];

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
            Self::Device => tr!("添加主屏幕入口或移动游戏目录"),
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
            Self::Device => (tr!("快捷方式与迁移"), IconName::Monitor),
        }
    }
}

impl AppShell {
    fn tool_list(&self, selected: Option<Tool>, spacious: bool, cx: &Context<Self>) -> Div {
        column()
            .gap(SPACE_S1)
            .children(Tool::ALL.iter().map(|&tool| {
                let (label, glyph) = tool.entry();
                let id = ("instance-tool", tool as usize);
                let button = if spacious {
                    let description = tool.description();
                    Button::with_content(
                        id,
                        format!("{label} - {description}"),
                        row()
                            .w_full()
                            .child(div().text_color(palette(cx).accent).child(icon(glyph)))
                            .child(
                                column()
                                    .flex_1()
                                    .gap(SPACE_S1)
                                    .child(TEXT_LABEL.apply(div().child(label)))
                                    .child(TEXT_CAPTION.apply(muted(description, cx))),
                            ),
                    )
                    .padding(SPACE_S3, SPACE_S3)
                } else {
                    Button::labeled_icon(id, label, glyph)
                };
                button
                    .tile()
                    .full_width()
                    .variant(ButtonVariant::Ghost)
                    .selected_row(selected == Some(tool))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if view.detail.tool != Some(tool) {
                            view.detail.tool = Some(tool);
                            reset_scroll(&view.detail.scroll);
                            cx.notify();
                        }
                    }))
            }))
    }

    pub(super) fn tools_page(
        &self,
        page: PageScaffold,
        instance: &Instance,
        compact: bool,
        spacious: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        if compact && self.detail.tool.is_none() {
            return page
                .track_scroll(&self.detail.tool_list_scroll)
                .body(self.tool_list(None, false, cx));
        }
        let tool = self.detail.tool.unwrap_or_default();
        let id = instance.id;
        // Only the selected tool builds its controls and any result lists.
        let panel = match tool {
            Tool::Health => self.health_panel(id, spacious, cx),
            Tool::SafeLaunch => self.safe_launch_panel(id, cx),
            Tool::Recovery => self.recovery_panel(id, cx),
            Tool::Storage => self.storage_panel(id, cx),
            Tool::Transfer => self.lan_panel(instance, compact, cx),
            Tool::Organize => self.organization_panel(id, cx),
            #[cfg(any(target_os = "linux", windows))]
            Tool::Shortcut => self.shortcut_panel(id, cx),
            #[cfg(target_os = "android")]
            Tool::Device => self
                .workspace_panel(cx)
                .child(TEXT_H3.apply(div().child(tool.entry().0)))
                .child(if instance.directory.is_some() {
                    self.mobile_actions(instance, self.instance_busy(id), cx)
                } else {
                    muted(tr!("实例还未安装完成"), cx)
                }),
        };
        let scroll = if tool == Tool::Transfer {
            &self.detail.lan_scroll
        } else {
            &self.detail.scroll
        };
        if compact {
            let page = page.track_scroll(scroll).body_header(Some(
                Button::back("all-instance-tools", tr!("全部工具"))
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.detail.tool = None;
                        cx.notify();
                    })),
            ));
            // A landscape phone can have less vertical space than the QR itself.
            // Fit it to the viewport and scroll only the transfer controls.
            if tool == Tool::Transfer
                && let Some(image) = self.detail.lan.as_ref().and_then(lan::Panel::pairing_image)
            {
                return page.fixed_body().body(
                    row()
                        .h_full()
                        .min_h_0()
                        .gap(SPACE_S2)
                        .child(
                            gpui_kit::img(image)
                                .w(relative(0.35))
                                .max_w(px(168.))
                                .h_full()
                                .max_h(px(168.))
                                .object_fit(gpui_kit::ObjectFit::Contain)
                                .flex_shrink_0(),
                        )
                        .child(
                            scrollable("lan-share-controls", scroll, panel)
                                .flex_1()
                                .h_full(),
                        ),
                );
            }
            return page.body(panel);
        }
        let menu = scrollable(
            "instance-tool-list",
            &self.detail.tool_list_scroll,
            self.tool_list(Some(tool), spacious, cx),
        )
        .w(relative(if spacious { 0.32 } else { 0.28 }))
        .max_w(DESKTOP_INSPECTOR_WIDTH)
        .h_full()
        .flex_shrink_0();
        page.fixed_body().body(
            row()
                .items_start()
                .gap(SPACE_S4)
                .flex_1()
                .min_h_0()
                .child(menu)
                .child(
                    scrollable(("instance-tool-panel", tool as usize), scroll, panel)
                        .flex_1()
                        .h_full(),
                ),
        )
    }
}
