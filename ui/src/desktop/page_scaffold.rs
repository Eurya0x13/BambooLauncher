use std::time::Instant;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use crate::design_system::{
    Button, palette, scrollable,
    tokens::{
        BUTTON_MEDIUM, DESKTOP_PAGE_TOP_PADDING, MOTION_NORMAL, MOTION_PAGE, SPACE_S1, SPACE_S2,
        SPACE_S3, SPACE_S4, SPACE_S6, STROKE_DIVIDER, TEXT_CAPTION, TEXT_H1, ui_length,
    },
};

#[derive(IntoElement)]
pub(super) struct PageScaffold {
    id: ElementId,
    title: SharedString,
    padding: Pixels,
    frame_width: Option<Pixels>,
    header_top: Pixels,
    header_bottom: Pixels,
    title_companion: Option<AnyElement>,
    topbar_back: Option<Button>,
    activities: Vec<PageActivity>,
    leading: Option<AnyElement>,
    image: Option<AnyElement>,
    subtitle: Option<AnyElement>,
    actions: Option<AnyElement>,
    toolbar: Option<AnyElement>,
    footer: Option<PageFooter>,
    inspector: Option<AnyElement>,
    body_header: Option<AnyElement>,
    body: Vec<AnyElement>,
    motion: Option<PageMotion>,
    surface_opacity: f32,
    scroll: Option<ScrollHandle>,
    fixed_body: bool,
    separated: bool,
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

#[derive(Clone, Copy)]
pub(super) enum PageMotion {
    MainPage,
    Body {
        started: Instant,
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
            started: Instant::now(),
            start_offset,
        }
    }

    pub(super) fn between_tabs(previous: usize, selected: usize) -> Self {
        Self::Tab {
            selected,
            start_offset: if selected > previous {
                SPACE_S6
            } else {
                -SPACE_S6
            },
        }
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
            title: title.into(),
            padding,
            frame_width: None,
            header_top: DESKTOP_PAGE_TOP_PADDING,
            header_bottom: SPACE_S4,
            title_companion: None,
            topbar_back: None,
            activities: Vec::new(),
            leading: None,
            image: None,
            subtitle: None,
            actions: None,
            toolbar: None,
            footer: None,
            inspector: None,
            body_header: None,
            body: Vec::new(),
            motion: None,
            surface_opacity: 1.,
            scroll: None,
            fixed_body: false,
            separated: false,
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

    pub(super) fn title_companion(mut self, element: Option<impl IntoElement>) -> Self {
        self.title_companion = element.map(IntoElement::into_any_element);
        self
    }

    pub(super) fn place_back(&mut self, button: Button, compact_header: bool) -> Option<Button> {
        if compact_header {
            self.topbar_back = Some(button.topbar());
            None
        } else {
            Some(button)
        }
    }

    pub(super) fn take_topbar_back(&mut self) -> Option<Button> {
        self.topbar_back.take()
    }

    // Only the current page contributes work indicators. The shell lays them out
    // outside the scroll container, independently of timed notifications.
    pub(super) fn add_activity(&mut self, activity: PageActivity) {
        self.activities.push(activity);
    }

    pub(super) fn take_activities(&mut self) -> Vec<PageActivity> {
        std::mem::take(&mut self.activities)
    }

    pub(super) fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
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

    pub(super) fn in_workspace(mut self, motion: Option<PageMotion>, surface_opacity: f32) -> Self {
        self.motion = motion;
        self.surface_opacity = surface_opacity;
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
        let heading = TEXT_H1.apply(
            div()
                .id("page-title")
                .role(Role::Heading)
                .aria_level(1)
                .child(self.title),
        );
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
            .children(self.image)
            .child(title_group)
            .children(self.actions);
        let header = frame(
            div().flex().flex_col().gap(SPACE_S3),
            self.padding,
            self.frame_width,
        )
        .pt(self.header_top)
        .when(!self.separated, |header| header.pb(self.header_bottom))
        .children(self.leading)
        .child(heading)
        .children(self.toolbar);

        let body_header = self.body_header.map(|content| {
            frame(div().flex_shrink_0(), self.padding, self.frame_width)
                .when(self.separated, |header| header.pt(SPACE_S4))
                .pb(SPACE_S2)
                .child(content)
        });
        let frame_body = frame(div(), self.padding, self.frame_width)
            .when(self.separated && body_header.is_none(), |body| {
                body.pt(SPACE_S4)
            })
            .when(self.fixed_body, |body| {
                body.flex().flex_col().h_full().min_h_0().pb(SPACE_S3)
            })
            .when(!self.fixed_body, |body| body.pb(self.padding))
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
            scrollable("page-scroll", &scroll, frame_body)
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
            .child(body)
            .children(self.inspector);
        let viewport = div().flex().flex_1().min_h_0().min_w_0().overflow_hidden();
        let body = match self.motion {
            Some(PageMotion::Tab {
                selected,
                start_offset,
            }) => viewport.child(body.with_animation(
                ("tab-body-enter", selected),
                Animation::new(MOTION_PAGE).with_easing(|t| 1. - (1. - t).powi(2)),
                move |body, progress| {
                    body.relative()
                        .left(ui_length(start_offset) * (1. - progress))
                        .opacity(0.60 + 0.40 * progress)
                },
            )),
            Some(PageMotion::Body {
                started,
                start_offset,
            }) if !cx.reduce_motion() => {
                let elapsed = started.elapsed();
                if elapsed < MOTION_NORMAL {
                    let remaining =
                        (1. - elapsed.as_secs_f32() / MOTION_NORMAL.as_secs_f32()).powi(3);
                    window.request_animation_frame();
                    viewport.child(body.relative().left(start_offset * remaining))
                } else {
                    body
                }
            }
            _ => body,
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
                    .when(self.separated, |header| {
                        header.border_b(STROKE_DIVIDER).border_color(colors.border)
                    })
                    .child(header),
            )
            .child(body);

        let page = div()
            .id(self.id)
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col();
        const CONTENT_ID: &str = "main-page-enter";
        let page = if matches!(self.motion, Some(PageMotion::MainPage)) {
            page.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(content.with_animation(
                        CONTENT_ID,
                        Animation::new(MOTION_PAGE).with_easing(|t| 1. - (1. - t).powi(2)),
                        |content, progress| {
                            content
                                .relative()
                                .top(SPACE_S6 * (1. - progress))
                                .opacity(0.55 + 0.45 * progress)
                        },
                    )),
            )
        } else {
            // Keep tab focus and underline state when the first tab switch ends page entry.
            page.child(content.id(CONTENT_ID))
        };

        page.when_some(self.footer, |page, footer| {
            page.child(
                div()
                    .flex_shrink_0()
                    .border_t(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .bg(colors.surface.opacity(self.surface_opacity))
                    .child(
                        frame(div().flex().flex_col(), self.padding, self.frame_width)
                            .justify_center()
                            .min_h(footer.min_content_height + 2. * footer.padding)
                            .py(footer.padding)
                            .child(footer.content),
                    ),
            )
        })
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/page_scaffold.rs"]
mod tests;
