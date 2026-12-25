mod turn;
pub use turn::PageTurn;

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
        ACCOUNT_INLINE_WIDTH, BUTTON_MEDIUM, COMPACT_HEADER_HEIGHT, COMPACT_HEADER_WIDTH,
        DESKTOP_PAGE_TOP_PADDING, MOTION_NORMAL, MOTION_PAGE_FADE, MOTION_PAGE_SLIDE,
        OVERVIEW_SPLIT_WIDTH, SPACE_S1, SPACE_S2, SPACE_S3, SPACE_S4, SPACE_S6, STROKE_DIVIDER,
        TEXT_CAPTION, TEXT_H1, TEXT_H2, TEXT_H3, ui_length,
    },
};

/// Space between a page body and its inspector.
pub const PANE_GAP: Pixels = SPACE_S6;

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
        android: bool,
    ) -> Self {
        let short = android && safe_height < COMPACT_HEADER_HEIGHT;
        let compact = short || (android && width - left - right < COMPACT_HEADER_WIDTH);

        Self {
            compact,
            short,
            width: (width - left - right).max(gpui_kit::px(1.)),
        }
    }

    pub fn single_pane_resources(self, scale: f32) -> bool {
        // Reserve room for readable results alongside a version picker.
        self.compact && self.width < gpui_kit::px(720.) * scale
    }

    pub fn stack_overview(self, scale: f32) -> bool {
        self.compact && self.width < OVERVIEW_SPLIT_WIDTH * scale
    }

    pub fn stack_account(self, scale: f32) -> bool {
        self.width < ACCOUNT_INLINE_WIDTH * scale
    }
}

#[derive(IntoElement)]
pub struct PageScaffold {
    id: ElementId,
    title: SharedString,
    large_title: bool,
    panel_title: bool,
    headerless: bool,
    padding: Pixels,
    frame_width: Option<Pixels>,
    header_top: Pixels,
    header_bottom: Pixels,
    body_bottom: Pixels,
    bottom_inset: Pixels,
    title_companion: Option<AnyElement>,
    back: Option<Button>,
    activities: Vec<PageActivity>,
    image: Option<AnyElement>,
    subtitle: Option<AnyElement>,
    actions: Option<AnyElement>,
    toolbar: Option<AnyElement>,
    footer: Option<PageFooter>,
    inspector: Option<AnyElement>,
    body_header: Option<AnyElement>,
    body: Vec<AnyElement>,
    motion: Option<PageMotion>,
    has_backdrop: bool,
    scroll: Option<ScrollHandle>,
    fixed_body: bool,
    separated: bool,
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

struct PageFooter {
    content: AnyElement,
    min_content_height: Pixels,
    padding: Pixels,
}

#[derive(Clone, Copy, PartialEq)]
pub enum PageMotion {
    MainPage {
        from_right: bool,
    },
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

const PAGE_FADE: Duration = if cfg!(target_os = "android") {
    MOTION_PAGE_FADE
} else {
    MOTION_NORMAL
};
const PAGE_SLIDE: Duration = if cfg!(target_os = "android") {
    MOTION_PAGE_SLIDE
} else {
    MOTION_NORMAL
};
const TAB_SLIDE: Duration = if cfg!(target_os = "android") {
    MOTION_NORMAL
} else {
    Duration::from_millis(MOTION_NORMAL.as_millis() as u64 * 3 / 4)
};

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
            PageMotion::MainPage { from_right } => (if from_right { 16. } else { -16. }, PAGE_FADE),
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
            large_title: false,
            panel_title: false,
            headerless: false,
            padding,
            frame_width: None,
            header_top: DESKTOP_PAGE_TOP_PADDING,
            header_bottom: SPACE_S4,
            body_bottom: padding,
            bottom_inset: Pixels::ZERO,
            title_companion: None,
            back: None,
            activities: Vec::new(),
            image: None,
            subtitle: None,
            actions: None,
            toolbar: None,
            footer: None,
            inspector: None,
            body_header: None,
            body: Vec::new(),
            motion: None,
            has_backdrop: false,
            scroll: None,
            fixed_body: false,
            separated: false,
            short: false,
        }
    }

    pub fn frame_width(mut self, width: Pixels) -> Self {
        self.frame_width = Some(width);
        self
    }

    /// Align the page with the shell's navigation bar.
    pub fn gutter(mut self, width: Pixels) -> Self {
        self.padding = width;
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

    pub fn large_title(mut self, enabled: bool) -> Self {
        self.large_title = enabled;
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

    pub fn identity(mut self, image: impl IntoElement, subtitle: impl IntoElement) -> Self {
        self.image = Some(image.into_any_element());
        self.subtitle = Some(subtitle.into_any_element());
        self
    }

    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub fn optional_toolbar(mut self, toolbar: Option<AnyElement>) -> Self {
        self.toolbar = toolbar;
        self
    }

    pub fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }

    pub fn separated(mut self) -> Self {
        self.separated = true;
        self
    }

    pub fn footer(self, content: impl IntoElement) -> Self {
        self.with_footer(content, Pixels::ZERO, SPACE_S3)
    }

    pub fn instance_footer(self, content: impl IntoElement) -> Self {
        let summary_height =
            TEXT_H1.line_height + SPACE_S1 + TEXT_CAPTION.line_height + STROKE_DIVIDER * 2.;
        self.with_footer(content, summary_height.max(BUTTON_MEDIUM), SPACE_S2)
    }

    fn with_footer(
        mut self,
        content: impl IntoElement,
        min_content_height: Pixels,
        padding: Pixels,
    ) -> Self {
        self.footer = Some(PageFooter {
            content: content.into_any_element(),
            min_content_height,
            padding,
        });
        self
    }

    pub fn inspector(mut self, inspector: impl IntoElement) -> Self {
        self.inspector = Some(inspector.into_any_element());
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

        if layout.short {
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
        .px(ui_length(padding))
        .when_some(width, |frame, width| frame.max_w(width).mx_auto())
}

impl RenderOnce for PageScaffold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let divider = if !cfg!(target_os = "android") || self.has_backdrop {
            gpui_kit::transparent_black()
        } else {
            colors.border
        };

        let section_gap = if self.short { SPACE_S2 } else { SPACE_S4 };

        let child_page = self.back.is_some();
        let title = div()
            .id("page-title")
            .role(Role::Heading)
            .aria_level(1)
            .when(self.short || self.large_title || child_page, |heading| {
                heading.truncate()
            })
            .child(self.title);

        let heading = if self.panel_title {
            div().child(TEXT_H2.apply(title))
        } else if child_page && self.short {
            div().child(TEXT_H3.apply(title))
        } else {
            div().child(TEXT_H1.apply(title).when(self.large_title, |title| {
                let (size, line) = if self.short { (26., 34.) } else { (38., 44.) };
                title
                    .text_size(ui_length(gpui_kit::px(size)))
                    .line_height(ui_length(gpui_kit::px(line)))
            }))
        };

        let title_group = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(SPACE_S3)
            .child(div().min_w_0().child(heading).children(self.subtitle))
            .children(self.title_companion);
        let heading = div()
            .flex()
            .items_center()
            .gap(SPACE_S3)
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
            .children(self.image)
            .child(title_group)
            .children(self.actions);
        let header = frame(
            div()
                .flex()
                .flex_col()
                .gap(if self.short { SPACE_S1 } else { SPACE_S3 }),
            self.padding,
            self.frame_width,
        )
        .pt(self.header_top)
        .when(!self.separated, |header| header.pb(self.header_bottom))
        .child(heading)
        .children(self.toolbar);

        // An inspector sits beside the body, inside the page gutter.
        let edge = self.inspector.as_ref().map(|_| ui_length(PANE_GAP));
        let body_header = self.body_header.map(|content| {
            frame(div().flex_shrink_0(), self.padding, self.frame_width)
                .when_some(edge, |header, edge| header.pr(edge))
                .when(self.separated, |header| header.pt(section_gap))
                .pb(SPACE_S2)
                .child(content)
        });
        let bottom_inset = self.bottom_inset;

        // Reserve the inset outside the scroll viewport. A footer already
        // owns this space, otherwise both the body and inspector need it.
        let reserve = bottom_inset > Pixels::ZERO && self.footer.is_none();
        let frame_body = frame(div(), self.padding, self.frame_width)
            .when_some(edge, |body, edge| body.pr(edge))
            .when(self.separated && body_header.is_none(), |body| {
                body.pt(section_gap)
            })
            .when(self.fixed_body, |body| {
                body.flex().flex_col().h_full().min_h_0().pb(SPACE_S3)
            })
            .when(!self.fixed_body, |body| body.pb(self.body_bottom))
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

            scrollable("page-scroll", &scroll, frame_body).when(
                reserve && remaining > Pixels::ZERO,
                |body| {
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
                },
            )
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
            .child(body)
            .children(self.inspector.map(|inspector| {
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .min_h_0()
                    .pt(section_gap)
                    .pb(section_gap)
                    .pr(ui_length(self.padding))
                    .child(inspector)
            }));
        let entry = self.motion.and_then(|motion| {
            // Parent and child use distinct page IDs but share one route viewport.
            let shared = matches!(
                motion,
                PageMotion::MainPage { .. } | PageMotion::Forward | PageMotion::Back
            );
            let key = if shared {
                ElementId::from("workspace-page-route")
            } else {
                self.id.clone()
            };
            let state = window.with_element_namespace(key, |window| {
                window.use_keyed_state("page-entry", cx, |_, _| {
                    Cell::<Option<(ElementId, PageEntry)>>::new(None)
                })
            });
            let state = state.read(cx);
            let now = Instant::now();
            let previous = state.take();
            // A second push in the same direction is a new destination, not a redraw.
            let changed = previous.as_ref().is_some_and(|(id, _)| *id != self.id);
            let previous = previous.map(|(_, entry)| entry);
            let entry = if changed && !cx.reduce_motion() {
                PageEntry::arrive(previous, motion, now)
            } else {
                PageEntry::update(previous, motion, now, cx.reduce_motion())
            };
            let sample = entry.sample(now);

            state.set(Some((self.id.clone(), entry)));

            if sample.is_some() {
                window.request_animation_frame();
            }
            sample
        });
        let route = matches!(
            self.motion,
            Some(PageMotion::MainPage { .. } | PageMotion::Forward | PageMotion::Back)
        );
        let body = body.when_some(entry.filter(|_| !route), |body, (offset, remaining)| {
            body.relative()
                .left(ui_length(offset))
                .opacity(1. - 0.29 * remaining)
        });
        let body = match self.motion {
            Some(PageMotion::Tab { selected, .. }) => {
                body.id(("tab-body", selected)).into_any_element()
            }
            _ => body.into_any_element(),
        };

        // Clip translated content only while moving. Keep settled pages free
        // of extra layout containers and leave focus outlines unobstructed.
        let viewport = |child: AnyElement, moving: bool| {
            if moving {
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(child)
                    .into_any_element()
            } else {
                child
            }
        };

        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .children((!self.headerless).then(|| {
                div()
                    .flex_shrink_0()
                    .child(header)
                    .when(self.separated, |container| {
                        container.child(
                            frame(div(), self.padding, self.frame_width)
                                .child(div().h(STROKE_DIVIDER).bg(divider)),
                        )
                    })
            }))
            .child(viewport(body, entry.is_some() && !route))
            .when_some(entry.filter(|_| route), |content, (offset, remaining)| {
                let main = matches!(self.motion, Some(PageMotion::MainPage { .. }));
                let rise = if main {
                    offset.abs() * 0.38
                } else {
                    Pixels::ZERO
                };
                content
                    .relative()
                    .left(ui_length(offset))
                    .top(ui_length(rise))
                    .opacity(1. - 0.35 * remaining)
            });

        let page = div()
            .id(self.id)
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(viewport(
                content.into_any_element(),
                entry.is_some() && route,
            ));

        page.when_some(self.footer, |page, footer| {
            page.child(
                div()
                    .flex_shrink_0()
                    .border_t(STROKE_DIVIDER)
                    .border_color(divider)
                    .when(!self.has_backdrop, |bar| bar.bg(colors.surface))
                    .child(
                        frame(div().flex().flex_col(), self.padding, self.frame_width)
                            .justify_center()
                            .min_h(footer.min_content_height + 2. * footer.padding + bottom_inset)
                            .pt(footer.padding)
                            .pb(footer.padding + bottom_inset)
                            .child(footer.content),
                    ),
            )
        })
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/page_scaffold.rs"]
mod tests;
