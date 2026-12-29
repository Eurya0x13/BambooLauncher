mod exposure;
mod turn;
pub use exposure::PageExposure;
pub use turn::{PageTransition, PageTurn};

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, linear_color_stop, linear_gradient,
};

use crate::design_system::{
    Button, IconName, inline_icon, palette, scrollable, spring_phase,
    tokens::{
        BUTTON_MEDIUM, COMPACT_HEADER_HEIGHT, COMPACT_PAGE_PADDING, MOTION_NORMAL,
        MOTION_PAGE_SLIDE, REGULAR_PAGE_PADDING, REGULAR_PAGE_TOP_PADDING, SPACE_S1, SPACE_S2,
        SPACE_S3, SPACE_S4, STROKE_DIVIDER, TEXT_DETAIL, TEXT_H1, TEXT_NAV_TITLE, compact_layout,
        title_text_style, ui_length,
    },
};

/// Blend the leading edge of scrolled content into the fixed header. The
/// overlay belongs to the viewport and never contributes to its scroll range.
pub fn scroll_edge(distance: Pixels, background: gpui_kit::Hsla) -> Option<Div> {
    if distance <= Pixels::ZERO || background.a <= 0. {
        return None;
    }

    let strength = (distance / SPACE_S3).min(1.);
    let fill = background.opacity(background.a * strength);
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(ui_length(SPACE_S3))
            .bg(linear_gradient(
                180.,
                linear_color_stop(fill, 0.),
                linear_color_stop(fill.opacity(0.), 1.),
            )),
    )
}

// Side insets are outside the workspace, so subtract each only once.
#[derive(Clone, Copy)]
pub struct WorkspaceLayout {
    pub compact: bool,
    pub short: bool,
    pub width: Pixels,
}

impl WorkspaceLayout {
    pub fn new(
        width: Pixels,
        safe_height: Pixels,
        left: Pixels,
        right: Pixels,
        scale: f32,
    ) -> Self {
        let width = (width - left - right).max(gpui_kit::px(1.));
        let short = safe_height < COMPACT_HEADER_HEIGHT * scale;
        let compact = compact_layout(f32::from(width) / scale, f32::from(safe_height) / scale);

        Self {
            compact,
            short,
            width,
        }
    }
}

#[derive(IntoElement)]
pub struct PageScaffold {
    id: ElementId,
    title: SharedString,
    panel_title: bool,
    headerless: bool,
    padding: Pixels,
    adaptive_gutter: bool,
    frame_width: Option<Pixels>,
    header_top: Pixels,
    header_bottom: Pixels,
    body_bottom: Pixels,
    bottom_inset: Pixels,
    title_companion: Option<AnyElement>,
    title_count: Option<SharedString>,
    back: Option<Button>,
    activities: Vec<PageActivity>,
    actions: Option<AnyElement>,
    toolbar: Option<AnyElement>,
    footer: Option<AnyElement>,
    body_header: Option<AnyElement>,
    body: Vec<AnyElement>,
    motion: Option<PageMotion>,
    has_backdrop: bool,
    scroll: Option<ScrollHandle>,
    fixed_body: bool,
    short: bool,
}

pub struct PageActivity {
    pub id: ElementId,
    pub message: SharedString,
    pub meter: Option<(&'static str, f32)>,
}

impl PageActivity {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            meter: None,
        }
    }

    pub fn with_progress(mut self, label: &'static str, done: usize, total: usize) -> Self {
        self.meter = (total > 0).then(|| (label, done.min(total) as f32 / total as f32));
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum PageMotion {
    Forward,
    Back,
    Body {
        event: Instant,
        start_offset: Pixels,
    },
    Tab {
        selected: usize,
        start_offset: Pixels,
    },
}

impl PageMotion {
    pub fn slide_from(start_offset: Pixels) -> Self {
        Self::Body {
            event: Instant::now(),
            start_offset,
        }
    }

    pub fn between_tabs(previous: usize, selected: usize) -> Self {
        Self::Tab {
            selected,
            start_offset: if selected > previous {
                SPACE_S3
            } else {
                -SPACE_S3
            },
        }
    }
}

const PAGE_SLIDE: Duration = MOTION_PAGE_SLIDE;
const TAB_SLIDE: Duration = MOTION_NORMAL;

// Start on first render so opening a heavy page cannot consume its transition.
#[derive(Clone, Copy)]
struct PageEntry {
    motion: PageMotion,
    turn: Option<PageTurn>,
}

impl PageEntry {
    fn update(previous: Option<Self>, motion: PageMotion, now: Instant, reduced: bool) -> Self {
        if reduced {
            return Self { motion, turn: None };
        }
        if let Some(entry) = previous.filter(|entry| entry.motion == motion) {
            return entry;
        }

        Self::arrive(previous, motion, now)
    }

    fn arrive(previous: Option<Self>, motion: PageMotion, now: Instant) -> Self {
        let (distance, duration) = match motion {
            PageMotion::Forward => (22., PAGE_SLIDE),
            PageMotion::Back => (-22., PAGE_SLIDE),
            PageMotion::Tab { start_offset, .. } | PageMotion::Body { start_offset, .. } => {
                (f32::from(start_offset), TAB_SLIDE)
            }
        };
        let last = previous.and_then(|entry| entry.turn);
        let turn = PageTurn::start(last, distance, now, duration);
        Self {
            motion,
            turn: Some(turn),
        }
    }

    fn sample(self, now: Instant) -> Option<(Pixels, f32)> {
        self.turn?
            .pose(now)
            .map(|(x, fade)| (gpui_kit::px(x), fade))
    }
}

impl PageScaffold {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, padding: Pixels) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            panel_title: false,
            headerless: false,
            padding,
            adaptive_gutter: padding == REGULAR_PAGE_PADDING,
            frame_width: None,
            header_top: REGULAR_PAGE_TOP_PADDING,
            header_bottom: SPACE_S4,
            body_bottom: padding,
            bottom_inset: Pixels::ZERO,
            title_companion: None,
            title_count: None,
            back: None,
            activities: Vec::new(),
            actions: None,
            toolbar: None,
            footer: None,
            body_header: None,
            body: Vec::new(),
            motion: None,
            has_backdrop: false,
            scroll: None,
            fixed_body: false,
            short: false,
        }
    }

    pub fn frame_width(mut self, width: Pixels) -> Self {
        self.frame_width = Some(width);
        self
    }

    /// The caller has already measured the gutter for the current layout.
    pub fn gutter(mut self, width: Pixels) -> Self {
        self.padding = width;
        self.adaptive_gutter = false;
        self
    }

    pub fn header_padding(mut self, top: Pixels, bottom: Pixels) -> Self {
        self.header_top = top;
        self.header_bottom = bottom;
        self
    }

    /// A full-bleed body can provide its own heading and back action.
    pub fn headerless(mut self) -> Self {
        self.headerless = true;
        self
    }

    pub fn body_bottom(mut self, padding: Pixels) -> Self {
        self.body_bottom = padding;
        self
    }

    pub fn panel_title(mut self) -> Self {
        self.panel_title = true;
        self
    }

    pub fn title_count(mut self, count: usize) -> Self {
        self.title_count = Some(tr_format!("{} 个", count).into());
        self
    }

    pub fn title_companion(mut self, element: Option<impl IntoElement>) -> Self {
        self.title_companion = element.map(IntoElement::into_any_element);
        self
    }

    pub fn place_back(&mut self, button: Button) {
        self.back = Some(button);
    }

    pub fn subpage(&mut self, title: &'static str, button: Button) {
        self.headerless = false;
        self.title = title.into();
        self.place_back(button);
    }

    // Only the current page contributes work indicators. The shell lays them out
    // outside the scroll container, independently of timed notifications.
    pub fn add_activity(&mut self, activity: PageActivity) {
        self.activities.push(activity);
    }

    pub fn take_activities(&mut self) -> Vec<PageActivity> {
        std::mem::take(&mut self.activities)
    }

    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }

    pub fn footer(mut self, content: impl IntoElement) -> Self {
        self.footer = Some(content.into_any_element());
        self
    }

    pub fn body_header(mut self, header: Option<impl IntoElement>) -> Self {
        self.body_header = header.map(IntoElement::into_any_element);
        self
    }

    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body.push(body.into_any_element());
        self
    }

    pub fn in_workspace(
        mut self,
        layout: WorkspaceLayout,
        motion: Option<PageMotion>,
        has_backdrop: bool,
        bottom_inset: Pixels,
    ) -> Self {
        self.short = layout.short;

        if self.adaptive_gutter {
            self.padding = if layout.compact {
                COMPACT_PAGE_PADDING
            } else {
                REGULAR_PAGE_PADDING
            };
        }
        if layout.compact {
            self.header_top = self.header_top.min(COMPACT_PAGE_PADDING);
        }
        if layout.short && !self.panel_title {
            self.header_top = self.header_top.min(SPACE_S2);
            self.header_bottom = self.header_bottom.min(SPACE_S2);
        }

        self.motion = motion;
        self.has_backdrop = has_backdrop;
        self.bottom_inset = bottom_inset;
        self
    }

    pub fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    // A virtual list takes the available height and owns its own scroll position.
    pub fn fixed_body(mut self) -> Self {
        self.fixed_body = true;
        self
    }
}

fn frame(element: Div, padding: Pixels, width: Option<Pixels>) -> Div {
    element
        .w_full()
        .min_w_0()
        .px(ui_length(padding))
        .when_some(width, |frame, width| frame.max_w(width).mx_auto())
}

impl RenderOnce for PageScaffold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let divider = if !super::design_system::tokens::compact_window(window) || self.has_backdrop
        {
            gpui_kit::transparent_black()
        } else {
            colors.border
        };

        let child_page = self.back.is_some();
        let title = div()
            .id("page-title")
            .role(Role::Heading)
            .aria_level(1)
            .when(self.short || child_page, |heading| heading.truncate())
            .child(self.title.clone());

        let title_style = if self.panel_title || self.short || child_page {
            TEXT_NAV_TITLE
        } else {
            TEXT_H1
        };
        // GPUI centers the line boxes, but the serif and fallback UI fonts have
        // different descents. Align the actual shaped baselines inside those boxes.
        let count = self.title_count.map(|count| {
            let baseline = |text: &SharedString, size, style: gpui_kit::TextStyle| {
                let run = style.to_run(text.len());
                let size = ui_length(size).to_pixels(window.rem_size());
                let line = window
                    .text_system()
                    .layout_line(text.to_string(), size, &[run], None);
                (line.ascent - line.descent) * 0.5
            };
            let title_font = title_text_style(window, gpui_kit::FontWeight::BOLD);
            let mut detail_font = window.text_style();
            detail_font.font_weight = TEXT_DETAIL.metrics().2;
            let offset = baseline(&self.title, title_style.metrics().0, title_font)
                - baseline(&count, TEXT_DETAIL.metrics().0, detail_font);
            TEXT_DETAIL.apply(
                div()
                    .flex_none()
                    .relative()
                    .top(offset)
                    .text_color(colors.text_muted)
                    .child(count),
            )
        });
        let heading = div().child(title_style.apply_title(title));

        let title_group = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(ui_length(SPACE_S3))
            .child(heading.min_w_0())
            .children(count)
            .children(self.title_companion);
        let heading = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(ui_length(SPACE_S3))
            .min_h(ui_length(BUTTON_MEDIUM))
            .when_some(self.back, |row, back| {
                row.child(div().flex_shrink_0().child(back)).child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .text_color(colors.text_muted)
                        .child(inline_icon(IconName::ChevronRight)),
                )
            })
            .child(title_style.label_group(title_group, &self.title))
            .children(self.actions);
        let header = frame(
            div()
                .flex()
                .flex_col()
                .gap(ui_length(if self.short { SPACE_S1 } else { SPACE_S3 })),
            self.padding,
            self.frame_width,
        )
        .pt(ui_length(self.header_top))
        .pb(ui_length(self.header_bottom))
        .child(heading)
        .children(self.toolbar);

        let body_header = self.body_header.map(|content| {
            frame(div().flex_shrink_0(), self.padding, self.frame_width)
                .pb(ui_length(SPACE_S2))
                .child(content)
        });
        let bottom_inset = self.bottom_inset;

        // A footer already reserves the bottom inset outside the scroll viewport.
        let reserve = bottom_inset > Pixels::ZERO && self.footer.is_none();
        let body_bottom = if self.fixed_body {
            self.body_bottom.min(SPACE_S3)
        } else {
            self.body_bottom
        };
        let frame_body = frame(div(), self.padding, self.frame_width)
            .pb(ui_length(body_bottom))
            .when(self.fixed_body, |body| {
                body.flex().flex_col().h_full().min_h_0()
            })
            .children(self.body);
        let body = if self.fixed_body {
            div()
                .id("page-scroll")
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(frame_body)
        } else {
            let scroll = self.scroll.unwrap_or_else(|| {
                window.with_element_namespace(self.id.clone(), |window| {
                    window
                        .use_keyed_state("page-scroll-state", cx, |_, _| ScrollHandle::new())
                        .read(cx)
                        .clone()
                })
            });
            let remaining = scroll.max_offset().y + scroll.offset().y;

            let edge = (!self.has_backdrop && !self.headerless)
                .then(|| scroll_edge(-scroll.offset().y, colors.canvas))
                .flatten();

            scrollable("page-scroll", &scroll, frame_body)
                .children(edge)
                .when(reserve && remaining > Pixels::ZERO, |body| {
                    let alpha = if self.has_backdrop { 0.45 } else { 1. };

                    let end = colors
                        .canvas
                        .opacity(alpha * (remaining / SPACE_S3).min(1.));

                    body.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(SPACE_S3)
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(end.opacity(0.), 0.),
                                linear_color_stop(end, 1.),
                            )),
                    )
                })
        }
        .flex_1();

        let body = if let Some(header) = body_header {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(header)
                .child(body)
                .into_any_element()
        } else {
            body.into_any_element()
        };

        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when(reserve, |area| area.pb(bottom_inset))
            .child(body);
        let transition = window.with_element_namespace(self.id.clone(), |window| {
            PageTransition::body(self.motion, window, cx)
        });
        let body = transition.apply(body);
        let body = match self.motion {
            Some(PageMotion::Tab { selected, .. }) => {
                body.id(("tab-body", selected)).into_any_element()
            }
            _ => body.into_any_element(),
        };

        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .children((!self.headerless).then(|| div().flex_shrink_0().child(header)))
            .child(body);

        let page = div()
            .id(self.id)
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content);

        page.when_some(self.footer, |page, footer| {
            page.child(
                div()
                    .flex_shrink_0()
                    .border_t(STROKE_DIVIDER)
                    .border_color(divider)
                    .child(
                        frame(div().flex().flex_col(), self.padding, self.frame_width)
                            .justify_center()
                            .pt(ui_length(SPACE_S3))
                            .pb(ui_length(SPACE_S3).to_pixels(window.rem_size()) + bottom_inset)
                            .child(footer),
                    ),
            )
        })
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/page_scaffold.rs"]
mod tests;
