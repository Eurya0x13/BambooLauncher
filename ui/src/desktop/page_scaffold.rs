use std::{cell::Cell, time::Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, linear_color_stop, linear_gradient,
};

use crate::design_system::{
    Button, IconName, Slide, inline_icon, motion_progress, palette, scrollable,
    tokens::{
        ACCOUNT_INLINE_WIDTH, BUTTON_MEDIUM, COMPACT_HEADER_HEIGHT, COMPACT_HEADER_WIDTH,
        DESKTOP_PAGE_TOP_PADDING, MOTION_NORMAL, MOTION_PAGE_FADE, MOTION_PAGE_SLIDE,
        NARROW_SIDEBAR_WIDTH, OVERVIEW_SPLIT_WIDTH, SHELL_SIDEBAR_WIDTH, SPACE_S1, SPACE_S2,
        SPACE_S3, SPACE_S4, STROKE_DIVIDER, TEXT_CAPTION, TEXT_H1, ui_length,
    },
};

// The left cutout lives inside the sidebar. Subtract each inset only once.
#[derive(Clone, Copy)]
pub(super) struct WorkspaceLayout {
    pub compact: bool,
    pub short: bool,
    pub sidebar: Pixels,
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

        let sidebar = if compact {
            NARROW_SIDEBAR_WIDTH + left
        } else {
            SHELL_SIDEBAR_WIDTH
        };

        Self {
            compact,
            short,
            sidebar,
            width: (width - sidebar - right).max(Pixels::ZERO),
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
pub(super) struct PageScaffold {
    id: ElementId,
    title: Option<SharedString>,
    large_title: bool,
    section_number: Option<&'static str>,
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

pub(super) struct PageActivity {
    pub id: ElementId,
    pub message: SharedString,
    pub meter: Option<(&'static str, f32)>,
}

impl PageActivity {
    pub(super) fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            meter: None,
        }
    }

    pub(super) fn with_progress(mut self, label: &'static str, done: usize, total: usize) -> Self {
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
pub(super) enum PageMotion {
    MainPage,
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
    pub(super) fn slide_from(start_offset: Pixels) -> Self {
        Self::Body {
            event: Instant::now(),
            start_offset,
        }
    }

    pub(super) fn between_tabs(previous: usize, selected: usize) -> Self {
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

// The event distinguishes repeated wizard steps. Start timing when the new
// content is rendered, so loading a page cannot consume its transition.
#[derive(Clone, Copy)]
struct PageEntry {
    motion: PageMotion,
    started: Option<Instant>,
    offset: Pixels,
    interrupted: Option<Slide>,
}

impl PageEntry {
    fn update(previous: Option<Self>, motion: PageMotion, now: Instant, reduced: bool) -> Self {
        if let Some(mut entry) = previous {
            if reduced {
                entry.started = None;
            }

            if entry.motion == motion {
                return entry;
            }

            // Early changes can share the current movement. Once the slide is
            // nearly settled, give the new selection its own cue from here.
            if matches!(
                (entry.motion, motion),
                (PageMotion::Tab { .. }, PageMotion::Tab { .. })
                    | (PageMotion::Body { .. }, PageMotion::Body { .. })
            ) && entry.remaining(now) > 0.
            {
                if entry.remaining(now) < 0.125 || entry.interrupted.is_some() {
                    let from = entry.interrupted.or_else(|| {
                        entry
                            .started
                            .map(|start| Slide::start(None, entry.offset, start))
                    });
                    let offset = match motion {
                        PageMotion::Tab { start_offset, .. }
                        | PageMotion::Body { start_offset, .. } => start_offset,
                        _ => unreachable!(),
                    };
                    entry.interrupted = Some(Slide::start(from, offset, now));
                    entry.started = Some(now);
                }

                entry.motion = motion;
                return entry;
            }
        }

        Self {
            motion,
            started: (!reduced).then_some(now),
            interrupted: None,
            offset: match motion {
                PageMotion::MainPage => Pixels::ZERO,
                PageMotion::Forward => SPACE_S3,
                PageMotion::Back => -SPACE_S3,
                PageMotion::Body { start_offset, .. } | PageMotion::Tab { start_offset, .. } => {
                    start_offset
                }
            },
        }
    }

    fn remaining(self, now: Instant) -> f32 {
        let Some(start) = self.started else {
            return 0.;
        };

        let duration = match self.motion {
            PageMotion::MainPage => MOTION_PAGE_FADE,
            PageMotion::Forward | PageMotion::Back => MOTION_PAGE_SLIDE,
            _ => return 1. - motion_progress(start, now, MOTION_NORMAL),
        };

        // Smoothstep keeps velocity at zero on both ends of a route transition.
        let t = (now.duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.);

        1. - t * t * (3. - 2. * t)
    }
}

impl PageScaffold {
    pub(super) fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        padding: Pixels,
    ) -> Self {
        Self {
            id: id.into(),
            title: Some(title.into()),
            section_number: None,
            large_title: false,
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

    pub(super) fn frame_width(mut self, width: Pixels) -> Self {
        self.frame_width = Some(width);
        self
    }

    pub(super) fn header_padding(mut self, top: Pixels, bottom: Pixels) -> Self {
        self.header_top = top;
        self.header_bottom = bottom;
        self
    }

    pub(super) fn body_bottom(mut self, padding: Pixels) -> Self {
        self.body_bottom = padding;
        self
    }

    pub(super) fn large_title(mut self, enabled: bool) -> Self {
        self.large_title = enabled;
        self
    }

    pub(super) fn section_number(mut self, number: &'static str) -> Self {
        self.section_number = Some(number);
        self
    }

    pub(super) fn title_companion(mut self, element: Option<impl IntoElement>) -> Self {
        self.title_companion = element.map(IntoElement::into_any_element);
        self
    }

    pub(super) fn place_back(&mut self, button: Button) {
        self.back = Some(button);
    }

    pub(super) fn subpage(&mut self, title: &'static str, button: Button) {
        self.title = Some(title.into());
        self.place_back(button);
    }

    // Transfer both elements together so the page never repeats a shell heading.
    pub(super) fn take_topbar_back(&mut self, android: bool) -> Option<(Button, SharedString)> {
        if !android {
            return None;
        }

        let back = self.back.take()?;
        Some((back, self.title.take()?))
    }

    fn has_heading(&self) -> bool {
        self.title.is_some()
            || self.subtitle.is_some()
            || self.image.is_some()
            || self.title_companion.is_some()
            || self.actions.is_some()
    }

    // Only the current page contributes work indicators. The shell lays them out
    // outside the scroll container, independently of timed notifications.
    pub(super) fn add_activity(&mut self, activity: PageActivity) {
        self.activities.push(activity);
    }

    pub(super) fn take_activities(&mut self) -> Vec<PageActivity> {
        std::mem::take(&mut self.activities)
    }

    pub(super) fn identity(mut self, image: impl IntoElement, subtitle: impl IntoElement) -> Self {
        self.image = Some(image.into_any_element());
        self.subtitle = Some(subtitle.into_any_element());
        self
    }

    pub(super) fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub(super) fn optional_toolbar(mut self, toolbar: Option<AnyElement>) -> Self {
        self.toolbar = toolbar;
        self
    }

    pub(super) fn toolbar(mut self, toolbar: impl IntoElement) -> Self {
        self.toolbar = Some(toolbar.into_any_element());
        self
    }

    pub(super) fn separated(mut self) -> Self {
        self.separated = true;
        self
    }

    pub(super) fn footer(self, content: impl IntoElement) -> Self {
        self.with_footer(content, Pixels::ZERO, SPACE_S3)
    }

    pub(super) fn instance_footer(self, content: impl IntoElement) -> Self {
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

    pub(super) fn inspector(mut self, inspector: impl IntoElement) -> Self {
        self.inspector = Some(inspector.into_any_element());
        self
    }

    pub(super) fn body_header(mut self, header: Option<impl IntoElement>) -> Self {
        self.body_header = header.map(IntoElement::into_any_element);
        self
    }

    pub(super) fn body(mut self, body: impl IntoElement) -> Self {
        self.body.push(body.into_any_element());
        self
    }

    pub(super) fn in_workspace(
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

    pub(super) fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    // A virtual list takes the available height and owns its own scroll position.
    pub(super) fn fixed_body(mut self) -> Self {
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
        let divider = if self.has_backdrop {
            gpui_kit::transparent_black()
        } else {
            colors.border
        };

        let section_gap = if self.short { SPACE_S2 } else { SPACE_S4 };

        let has_heading = self.has_heading();
        let show_title = self.title.is_some();
        let has_identity = show_title || self.subtitle.is_some();
        let title = div()
            .id("page-title")
            .role(Role::Heading)
            .aria_level(1)
            .when(
                self.short || self.large_title || self.back.is_some(),
                |heading| heading.truncate(),
            )
            .children(self.title);

        let heading = if let Some(number) = self.section_number {
            div()
                .flex()
                .items_center()
                .gap(SPACE_S2)
                .child(div().text_color(colors.accent).child(number))
                .child(div().text_color(colors.text_muted).child("/"))
                .child(title)
        } else {
            div().child(TEXT_H1.apply(title).when(self.large_title, |title| {
                title
                    .text_size(ui_length(gpui_kit::px(38.)))
                    .line_height(ui_length(gpui_kit::px(44.)))
            }))
        };

        let show_group = has_identity || self.title_companion.is_some();
        let title_group = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(SPACE_S3)
            .when(has_identity, |group| {
                group.child(
                    div()
                        .min_w_0()
                        .when(show_title, |d| d.child(heading))
                        .children(self.subtitle),
                )
            })
            .children(self.title_companion);
        let heading = div()
            .flex()
            .items_center()
            .gap(SPACE_S3)
            .min_h(ui_length(BUTTON_MEDIUM))
            .when_some(self.back, |row, back| {
                row.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(SPACE_S3)
                        .text_color(colors.text_muted)
                        .child(back)
                        .child(inline_icon(IconName::ChevronRight)),
                )
            })
            .children(self.image)
            .when(show_group, |row| row.child(title_group))
            .children(self.actions);
        let header = frame(
            div()
                .flex()
                .flex_col()
                .gap(if self.short { SPACE_S1 } else { SPACE_S3 }),
            self.padding,
            self.frame_width,
        )
        .when_else(
            has_heading || self.toolbar.is_some(),
            |header| {
                header
                    .pt(self.header_top)
                    .when(!self.separated, |header| header.pb(self.header_bottom))
            },
            |header| header.pt(SPACE_S3),
        )
        .when(has_heading, |header| header.child(heading))
        .children(self.toolbar);

        let body_header = self.body_header.map(|content| {
            frame(div().flex_shrink_0(), self.padding, self.frame_width)
                .when(self.separated, |header| header.pt(section_gap))
                .pb(SPACE_S2)
                .child(content)
        });
        let bottom_inset = self.bottom_inset;

        // Reserve the inset outside the scroll viewport. A footer already
        // owns this space, otherwise both the body and inspector need it.
        let reserve = bottom_inset > Pixels::ZERO && self.footer.is_none();
        let frame_body = frame(div(), self.padding, self.frame_width)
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
            .children(self.inspector);
        let entry = self.motion.and_then(|motion| {
            let state = window.with_element_namespace(self.id.clone(), |window| {
                window.use_keyed_state("page-entry", cx, |_, _| Cell::new(None))
            });
            let state = state.read(cx);
            let now = Instant::now();
            let entry = PageEntry::update(state.get(), motion, now, cx.reduce_motion());
            let remaining = entry.remaining(now);

            state.set(Some(entry));

            if remaining > 0. {
                window.request_animation_frame();

                if let Some(slide) = entry.interrupted {
                    Some((slide.sample(now).unwrap_or_default(), 0.))
                } else {
                    Some((entry.offset * remaining, remaining))
                }
            } else {
                None
            }
        });
        let route = matches!(
            self.motion,
            Some(PageMotion::MainPage | PageMotion::Forward | PageMotion::Back)
        );
        let body = body.when_some(entry.filter(|_| !route), |body, (offset, remaining)| {
            body.relative()
                .left(ui_length(offset))
                .opacity(1. - 0.12 * remaining)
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
            .child(
                div()
                    .flex_shrink_0()
                    .child(header)
                    .when(self.separated, |container| {
                        container.child(
                            frame(div(), self.padding, self.frame_width)
                                .child(div().h(STROKE_DIVIDER).bg(divider)),
                        )
                    }),
            )
            .child(viewport(body, entry.is_some() && !route))
            .when_some(entry.filter(|_| route), |content, (offset, remaining)| {
                if self.motion == Some(PageMotion::MainPage) {
                    content.opacity(1. - 0.38 * remaining)
                } else {
                    content
                        .relative()
                        .left(ui_length(offset))
                        .opacity(1. - 0.22 * remaining)
                }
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
                entry.is_some()
                    && matches!(self.motion, Some(PageMotion::Forward | PageMotion::Back)),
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
