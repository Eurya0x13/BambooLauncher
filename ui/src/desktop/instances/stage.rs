//! The header and launch bar stay fixed while the active section scrolls.
use super::*;
use crate::design_system::Divider;
use crate::desktop::staging::{line_width, stage_panel, units};
use bamboo_ui_home::layout::Layout;
use bamboo_ui_instances::rows::CardCounts;
use gpui_kit::FontWeight;

/// The content kinds share one tab of the saved state. The strip shows each on its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Page(DetailTab),
    Content(ResourceKind),
}

/// The monitor redraws the same bottom slot independently during downloads.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct DetailLayout {
    pub(super) width: f32,
    pub(super) body_height: f32,
    inset: f32,
    top: f32,
    bottom: f32,
    gap: f32,
    strip: f32,
}

impl DetailLayout {
    fn new(span: f32, height: f32, compact: bool) -> Self {
        let inset = Grid::gutter(span, compact);
        let [mut top, mut bottom, mut gap] = Grid::frame(compact);
        let mut strip = Grid::strip_height(compact);
        let header = f32::from(BUTTON_LARGE);
        let target = logical::CONTROL_TOUCH_MIN_TARGET;
        let body = height - top - bottom - strip - 2. * gap - header;

        // In a letterboxed window, spend the gutters before clipping the only row.
        if compact && body < target + f32::from(BUTTON_MEDIUM + SPACE_S4) {
            top = 0.;
            bottom = 0.;
            gap = 0.;
            strip = target;
        }

        Self {
            width: (span - inset * 2.).max(1.),
            body_height: height - top - bottom - strip - 2. * gap - header,
            inset,
            top,
            bottom,
            gap,
            strip,
        }
    }
}

impl AppShell {
    pub(in crate::desktop) fn detail_layout(&self, chrome: Layout) -> DetailLayout {
        let scale = self.appearance.ui_scale();
        DetailLayout::new(
            chrome.width / scale,
            (chrome.height - chrome.header) / scale,
            self.appearance.compact,
        )
    }

    pub(in crate::desktop) fn instance_stage(
        &self,
        id: ItemId,
        layout: DetailLayout,
        page: PageScaffold,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(instance) = self.library.instance(id) else {
            return div().size_full().child(page);
        };
        let parent = self.detail_parent();
        let scale = self.appearance.ui_scale();
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let label = line_width(parent, TEXT_ACTION.size * scale, &style, window) / scale;
        let back_width = (label.ceil() + f32::from(BUTTON_PADDING * 2. + ICON_INLINE + SPACE_S2))
            .max(f32::from(BUTTON_MIN_WIDTH_MEDIUM));
        let gap = Grid::frame(self.appearance.compact)[2];
        let divider = 1. / window.scale_factor() / scale;
        let available = layout.width - gap * 2. - divider;
        let (back, back_width) = if available - back_width < logical::CONTROL_TOUCH_MIN_TARGET {
            let button = Button::icon_only(
                "back-from-instance",
                tr_format!("返回{}", parent),
                IconName::ArrowLeft,
            )
            .variant(ButtonVariant::Tonal);
            (button, f32::from(BUTTON_MEDIUM))
        } else {
            (Button::back("back-from-instance", parent), back_width)
        };
        let back = back
            .track_focus(&self.detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));
        let remaining = available - back_width;
        let (tabs, body) = self.detail_tabs(instance, remaining.max(1.), page, window, cx);
        let header = row()
            .w_full()
            .flex_none()
            .gap(units(gap))
            .child(div().w(units(back_width)).flex_none().child(back))
            .child(Divider::Vertical)
            .child(tabs);
        let panel = if self.detail.tab == DetailTab::Logs && self.detail.logs.split_visible() {
            div().occlude()
        } else {
            stage_panel(cx)
        };
        let panel = panel
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(body);

        column()
            .relative()
            .size_full()
            .px(units(layout.inset))
            .pt(units(layout.top))
            .pb(units(layout.bottom + layout.strip + layout.gap))
            .gap(units(layout.gap))
            .child(header)
            .child(panel)
            .when(!self.live_instance_strip(id), |page| {
                page.child(self.detail_strip(instance, layout, window, cx))
            })
    }

    pub(in crate::desktop) fn live_instance_strip(&self, id: ItemId) -> bool {
        self.downloads
            .iter()
            .any(|job| job.id == id && job.in_progress())
    }

    pub(in crate::desktop) fn detail_strip(
        &self,
        instance: &Instance,
        layout: DetailLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .absolute()
            .occlude()
            .left(units(layout.inset))
            .bottom(units(layout.bottom))
            .w(units(layout.width))
            .h(units(layout.strip))
            .flex()
            .items_center()
            .child(Divider::Top)
            .child(self.instance_strip(instance, layout.width, window, cx))
    }

    /// Everything the instance holds, then the ways to change and inspect it.
    fn detail_tabs(
        &self,
        instance: &Instance,
        width: f32,
        page: PageScaffold,
        window: &Window,
        cx: &Context<Self>,
    ) -> (impl IntoElement + use<>, Div) {
        use View::{Content, Page};

        let views = [
            Page(DetailTab::Mods),
            Content(ResourceKind::Texture),
            Content(ResourceKind::Shader),
            Content(ResourceKind::Data),
            Content(ResourceKind::World),
            Page(DetailTab::Settings),
            Page(DetailTab::Tools),
            Page(DetailTab::Logs),
        ];
        let label = |view: View| -> gpui_kit::SharedString {
            let (title, count) = match view {
                Page(DetailTab::Mods) => (tr!("模组"), instance.mods.len()),
                Page(DetailTab::Tools) => (tr!("工具"), 0),
                Page(DetailTab::Logs) => (tr!("日志"), 0),
                Page(_) => (tr!("设置"), 0),
                Content(kind) => (kind.label(), instance.content_count(kind)),
            };
            if count == 0 {
                title.into()
            } else {
                format!("{title} {}", CardCounts::display(count)).into()
            }
        };
        let current = match self.detail.tab {
            DetailTab::Content => Content(self.detail.content.kind),
            tab => Page(tab),
        };
        let (strip, body) = self.detail.tabs.pager(
            "instance-view",
            views.map(|view| (view, label(view))),
            current,
            width,
            page,
            window,
            cx,
            cx.listener(|shell, &view, window, cx| match view {
                Page(tab) => shell.set_detail_tab(tab, window, cx),
                Content(kind) => shell.open_content_category(kind, window, cx),
            }),
        );

        let tabs = div()
            .id("instance-views")
            .role(Role::TabList)
            .aria_label(tr!("实例详情"))
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(self.detail.tabs.handle())
            .on_scroll(cx.listener(|view, _, _, _| view.detail.tabs.stop()))
            .child(strip);
        (tabs, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterboxed_detail_keeps_a_touch_row_and_the_launch_actions() {
        let layout = DetailLayout::new(200., 186., true);
        let controls = f32::from(BUTTON_MEDIUM + SPACE_S2);
        assert!(layout.body_height >= controls + logical::CONTROL_TOUCH_MIN_TARGET);
        assert!(layout.strip >= logical::CONTROL_TOUCH_MIN_TARGET);
    }

    #[test]
    fn detail_and_library_use_the_same_edges_and_launch_height() {
        for [width, height] in [[700., 350.], [1100., 470.], [1240., 850.], [2020., 980.]] {
            let compact = width < BREAKPOINT_COMPACT_WIDTH || height <= BREAKPOINT_COMPACT_HEIGHT;
            let layout = DetailLayout::new(width, height, compact);
            let grid = Grid::new([width, height], compact, false, true, 12);
            assert_eq!(layout.width, grid.width);
            assert_eq!(layout.inset, grid.padding);
            assert_eq!(layout.strip, grid.strip);
            let occupied = layout.top
                + layout.bottom
                + layout.strip
                + layout.gap * 2.
                + f32::from(BUTTON_LARGE)
                + layout.body_height;
            assert!((occupied - height).abs() < 0.01);
            assert!(layout.body_height > layout.strip);
        }
    }
}
