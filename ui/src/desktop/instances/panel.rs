//! Both layouts route detail tabs through the same content and scroll state.
use super::*;
#[cfg(target_os = "android")]
use crate::design_system::sized_icon;
use crate::desktop::home::Wings;
use bamboo_ui_home::layout::Layout;

pub(super) const PANEL_INSET: f32 = if cfg!(target_os = "android") {
    logical::SPACE_S3
} else {
    logical::SPACE_S6
};

#[cfg(target_os = "android")]
const STAGE_ROW_INSET: f32 = logical::SPACE_TIGHT;

pub(super) fn panel_rule(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .h(STROKE_DIVIDER)
        .bg(palette(cx).divider())
}

impl AppShell {
    /// Rows of the phone panel. Text and dividers line up with the settings form,
    /// and the touch feedback reaches slightly into the gutter.
    #[cfg(target_os = "android")]
    pub(in crate::desktop) fn stage_rows(
        &self,
        rows: impl IntoIterator<Item = Button>,
        cx: &Context<Self>,
    ) -> Div {
        let inset = ui_length(px(STAGE_ROW_INSET));

        div()
            .mx(-inset)
            .children(rows.into_iter().enumerate().map(|(index, button)| {
                div()
                    .when(index > 0, |slot| slot.child(panel_rule(cx).mx(inset)))
                    .child(button)
            }))
    }

    #[cfg(target_os = "android")]
    pub(in crate::desktop) fn stage_row(
        c: Palette,
        f: crate::design_system::ButtonMotion,
        active: bool,
        glyph: Option<IconName>,
        text: Div,
        trailing: IconName,
    ) -> Div {
        let fill = if active {
            c.surface_selected
        } else {
            c.surface_hover.opacity(f.tint.max(f.depth.clamp(0., 1.)))
        };

        row()
            .w_full()
            .min_h(ui_length(METRIC_PANEL_ROW))
            .px(ui_length(px(STAGE_ROW_INSET)))
            .py(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_COMPACT))
            .bg(fill)
            .g2(Curve::Control)
            .children(glyph.map(|glyph| {
                div()
                    .flex_shrink_0()
                    .text_color(c.accent)
                    .child(sized_icon(glyph, ICON_MEDIUM))
            }))
            .child(text.flex_1().min_w_0())
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(c.text_muted)
                    .child(sized_icon(trailing, ICON_COMPACT)),
            )
    }

    /// The name of the current view, shared by the panel and the way back to it.
    pub(super) fn detail_view_title(&self) -> &'static str {
        match self.detail.tab {
            DetailTab::Overview => tr!("概览"),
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
        cx: &Context<Self>,
    ) -> PageScaffold {
        let mobile = cfg!(target_os = "android");
        let title = self.detail_view_title();
        let page = PageScaffold::new(("instance-panel", id), title, px(PANEL_INSET))
            .panel_title()
            .track_scroll(&self.detail.scroll);
        let page = if mobile {
            page.header_padding(SPACE_S1, SPACE_S1)
                .body_bottom(SPACE_S4)
                .when(
                    matches!(
                        self.detail.tab,
                        DetailTab::Settings | DetailTab::Tools | DetailTab::Logs
                    ),
                    |page| page.headerless(),
                )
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
            DetailTab::Overview => page.body(self.instance_overview(instance, true, false, cx)),
            DetailTab::Settings => {
                self.stage_preferences(page, mobile || height < 700., instance, cx)
            }
            DetailTab::Mods => self.mods_panel(page, instance, wings, cx),
            DetailTab::Content => self.content_page(page, instance, mobile, cx),
            DetailTab::Tools => {
                #[cfg(target_os = "android")]
                if self.appearance.staged {
                    self.tool_list(page, id, cx)
                } else {
                    let layout = WorkspaceLayout {
                        short: true,
                        compact: true,
                        width: px(wings.right),
                    };
                    self.tools_page(page, id, layout, false, cx)
                }
                #[cfg(not(target_os = "android"))]
                {
                    use crate::desktop::staging::{BOTTOM, TOP};
                    self.stage_tools(page, id, height - TOP - BOTTOM, cx)
                }
            }
            DetailTab::Logs => self.instance_logs(page, id, true, mobile, cx),
        }
    }
}
