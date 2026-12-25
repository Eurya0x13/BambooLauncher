//! Both layouts route detail tabs through the same content and scroll state.
use super::*;
use crate::desktop::home::Wings;
use bamboo_ui_home::layout::Layout;

pub(super) const PANEL_INSET: f32 = if cfg!(target_os = "android") {
    logical::SPACE_S3
} else {
    logical::SPACE_S6
};

#[cfg(target_os = "android")]
pub(super) fn panel_rule(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .h(STROKE_DIVIDER)
        .bg(palette(cx).divider())
}

impl AppShell {
    pub(in crate::desktop) fn instance_panel(
        &self,
        id: ItemId,
        wings: Wings,
        chrome: Layout,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let mobile = cfg!(target_os = "android");
        let title = match self.detail.tab {
            DetailTab::Overview if mobile => tr!("概览"),
            DetailTab::Settings | DetailTab::Overview => tr!("设置"),
            DetailTab::Mods => tr!("模组"),
            DetailTab::Content => self.detail.content.kind.label(),
            DetailTab::Tools => tr!("工具"),
            DetailTab::Logs => tr!("日志"),
        };
        let page = PageScaffold::new(("instance-panel", id), title, px(PANEL_INSET))
            .panel_title()
            .track_scroll(&self.detail.scroll);
        let page = if mobile {
            page.header_padding(SPACE_S1, SPACE_S1)
                .body_bottom(SPACE_S2)
                .when(matches!(self.detail.tab, DetailTab::Settings), |page| {
                    page.headerless()
                })
        } else {
            page.header_padding(SPACE_S4, SPACE_S2)
                .body_bottom(SPACE_S4)
        };
        let Some(instance) = self.library.instance(id) else {
            return page;
        };
        let height = (chrome.height - chrome.header) / wings.scale;

        self.instance_panel_body(page, instance, wings, height, cx)
    }

    pub(super) fn instance_panel_body(
        &self,
        page: PageScaffold,
        instance: &Instance,
        wings: Wings,
        height: f32,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let mobile = cfg!(target_os = "android");
        let id = instance.id;
        match self.detail.tab {
            DetailTab::Overview if mobile => {
                page.body(self.instance_overview(instance, true, false, cx))
            }
            DetailTab::Settings | DetailTab::Overview => {
                self.stage_preferences(page, mobile || height < 700., instance, cx)
            }
            DetailTab::Mods => self.mods_panel(page, instance, wings, cx),
            DetailTab::Content => self.content_page(page, instance, mobile, cx),
            DetailTab::Tools => {
                use crate::desktop::staging::{BOTTOM, TOP};
                self.stage_tools(page, id, height - TOP - BOTTOM, cx)
            }
            DetailTab::Logs => self.instance_logs(page, id, true, mobile, cx),
        }
    }
}
