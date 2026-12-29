//! Both layouts route detail tabs through the same content and scroll state.
use super::*;
use crate::desktop::home::Wings;
use bamboo_ui_home::layout::Layout;

pub(super) fn panel_inset(compact: bool) -> f32 {
    if compact {
        logical::SPACE_S3
    } else {
        logical::SPACE_S6
    }
}

impl AppShell {
    /// The name of the current view, shared by the panel and the way back to it.
    pub(super) fn detail_view_title(&self) -> &'static str {
        match self.detail.tab {
            DetailTab::Settings => tr!("设置"),
            DetailTab::Mods => tr!("模组"),
            DetailTab::Content => self.detail.content.kind.label(),
            DetailTab::Tools => tr!("工具"),
            DetailTab::Logs => tr!("日志"),
        }
    }

    pub(in crate::desktop) fn instance_panel(
        &self,
        id: ItemId,
        wings: Wings,
        chrome: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let Some(instance) = self.library.instance(id) else {
            let mut page =
                PageScaffold::new("missing-instance", tr!("实例详情"), REGULAR_PAGE_PADDING);
            if !self.rail_names_page() {
                let back = Button::back("back-from-instance", self.detail_parent())
                    .track_focus(&self.detail.back_focus)
                    .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));
                page.place_back(back);
            }
            return page.body(empty(tr!("此实例已删除。"), cx));
        };
        let mobile = self.appearance.compact;
        let title = self.detail_view_title();
        let page = PageScaffold::new(("instance-panel", id), title, px(panel_inset(mobile)))
            .panel_title()
            .track_scroll(&self.detail.scroll);
        let page = if mobile {
            page.header_padding(px(panel_inset(mobile)), SPACE_S2)
                .body_bottom(SPACE_S4)
                .when(
                    matches!(self.detail.tab, DetailTab::Settings | DetailTab::Tools),
                    |page| page.headerless(),
                )
        } else {
            page.header_padding(SPACE_S4, SPACE_S2)
                .body_bottom(SPACE_S4)
        };
        let height = (chrome.height - chrome.header) / wings.scale;

        match self.detail.tab {
            DetailTab::Settings => {
                self.stage_preferences(page, mobile || height < 700., instance, cx)
            }
            DetailTab::Mods => self.mods_panel(page, instance, wings, window, cx),
            DetailTab::Content => self.content_page(page, instance, mobile, cx),
            DetailTab::Tools if mobile => self.tool_list(page, id, cx),
            DetailTab::Tools => self.stage_tools(page, id, cx),
            DetailTab::Logs => {
                let width = wings.right / wings.scale - 2. * panel_inset(mobile);
                self.instance_logs(page, id, width, height, cx)
            }
        }
    }
}
