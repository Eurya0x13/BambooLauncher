use gpui_kit::base::Dialog;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Edges, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Role, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::tokens::{
    COMPACT_HEADER_HEIGHT, LAYOUT_DIALOG_WIDTH, MEASURE_TOUCH_CONTENT_FLOOR, MOTION_FAST,
    MOTION_NORMAL, RADIUS_FLOATING, RADIUS_PANEL, SPACE_S2, SPACE_S3, SPACE_S4, SPACE_S6,
    STROKE_DIVIDER, TEXT_BODY, TEXT_CARD_TITLE, TEXT_H2, modal_shadow, short_landscape, ui_length,
};
use super::{Continuous, Curve, palette};

struct DialogLayout {
    width: Pixels,
    max_height: Pixels,
    inset: Pixels,
    gap: Pixels,
    /// The outline takes its width from the content on touch devices.
    stroke: Pixels,
    short: bool,
}

fn dialog_layout(
    viewport: Size<Pixels>,
    safe: Edges<Pixels>,
    rem: Pixels,
    picker: bool,
    touch: bool,
) -> DialogLayout {
    // The modal host centers on the full surface. Mirror the larger inset
    // so even an asymmetric camera cutout leaves the close button reachable.
    let edge = safe.top.max(safe.bottom);
    let width = viewport.width - 2. * safe.left.max(safe.right);
    let height = viewport.height - 2. * edge;
    let compact = height < ui_length(COMPACT_HEADER_HEIGHT).to_pixels(rem);

    // Judge the phone by the same safe viewport as the shell's density.
    let short = touch
        && short_landscape(
            (viewport.width - safe.left - safe.right).into(),
            (viewport.height - safe.top - safe.bottom).into(),
        );
    let inset = if short {
        SPACE_S3
    } else if picker || compact {
        SPACE_S4
    } else {
        SPACE_S6
    };
    let gap = if short {
        SPACE_S2
    } else if picker {
        SPACE_S3
    } else {
        inset
    };

    // The floor counts from the screen edge, so a physical inset is part of it.
    let margin = if short {
        (px(MEASURE_TOUCH_CONTENT_FLOOR) - edge).max(Pixels::ZERO)
    } else {
        inset
    };

    DialogLayout {
        width: ui_length(LAYOUT_DIALOG_WIDTH)
            .to_pixels(rem)
            .min((width - 2. * inset).max(Pixels::ZERO)),
        max_height: (height - 2. * margin).max(Pixels::ZERO),
        inset,
        gap,
        stroke: if touch { STROKE_DIVIDER } else { Pixels::ZERO },
        short,
    }
}

pub struct FormDialog<'a> {
    title: SharedString,
    focus: &'a FocusHandle,
    before: Option<AnyElement>,
    after: Option<AnyElement>,
    exit: f32,
    picker: bool,
}

impl<'a> FormDialog<'a> {
    pub fn new(title: impl Into<SharedString>, focus: &'a FocusHandle) -> Self {
        Self {
            title: title.into(),
            focus,
            before: None,
            after: None,
            exit: 0.,
            picker: false,
        }
    }

    pub fn picker(mut self) -> Self {
        self.picker = true;
        self
    }

    pub fn exit_progress(mut self, progress: f32) -> Self {
        self.exit = progress;
        self
    }

    pub fn leading(mut self, element: Option<impl IntoElement>) -> Self {
        self.before = element.map(IntoElement::into_any_element);
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.after = Some(element.into_any_element());
        self
    }

    fn layout(&self, window: &Window) -> DialogLayout {
        #[cfg(target_os = "android")]
        let safe = crate::android_insets::logical(window).0;
        #[cfg(not(target_os = "android"))]
        let safe = Edges::default();

        dialog_layout(
            window.viewport_size(),
            safe,
            window.rem_size(),
            self.picker,
            cfg!(target_os = "android"),
        )
    }

    /// Available row width after padding and the safe area.
    pub fn content_width(&self, window: &Window) -> Pixels {
        let layout = self.layout(window);
        (layout.width - 2. * (layout.inset + layout.stroke)).max(Pixels::ZERO)
    }

    pub fn render(
        self,
        content: impl IntoElement,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
        window: &Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let exit = self.exit;
        let layout = self.layout(window);
        let touch = cfg!(target_os = "android");
        let (radius, curve) = if touch {
            (RADIUS_PANEL, Curve::Panel)
        } else {
            (RADIUS_FLOATING, Curve::Floating)
        };
        let title_style = if layout.short {
            TEXT_CARD_TITLE
        } else {
            TEXT_H2
        };
        let panel = div()
            .id("form-dialog-panel")
            .occlude()
            .w(layout.width)
            .max_h(layout.max_height)
            .flex()
            .flex_col()
            .rounded(radius)
            .text_color(colors.text)
            .shadow(vec![modal_shadow(colors.shadow)])
            .bg(colors.floating_surface())
            .when(touch, |panel| {
                panel.border(layout.stroke).border_color(colors.hairline())
            })
            .g2_stroke(curve, STROKE_DIVIDER);

        let scrim = div().size_full().bg(colors.scrim);
        let dialog = Dialog::new(cx)
            .accessibility_label(self.title.clone())
            .focus_handle(self.focus.clone())
            .close_on_backdrop_press(self.picker)
            // The active control owns Enter.
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .on_close(move |_, window, cx| on_cancel(window, cx))
            .backdrop(scrim.with_animation(
                "form-dialog-scrim",
                Animation::new(MOTION_FAST).with_easing(super::spring_progress),
                move |scrim, t| scrim.opacity(t * (1. - exit)),
            ))
            .popup(
                TEXT_BODY
                    .apply(
                        panel.child(
                            div()
                                .id("form-dialog-body")
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(layout.gap)
                                .p(layout.inset)
                                .child(
                                    div()
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(SPACE_S3)
                                        .children(self.before)
                                        .child(
                                            title_style.apply(
                                                div()
                                                    .id("form-dialog-title")
                                                    .role(Role::Heading)
                                                    .aria_level(2)
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(self.title),
                                            ),
                                        )
                                        .children(self.after),
                                )
                                .child(content),
                        ),
                    )
                    .with_animation(
                        "form-dialog-enter",
                        Animation::new(MOTION_NORMAL).with_easing(super::spring_progress),
                        move |panel, t| {
                            panel
                                .relative()
                                .top(SPACE_S2 * (1. - t + exit))
                                .opacity((0.38 + 0.62 * t) * (1. - exit))
                        },
                    ),
            );

        // GPUI defers the dialog. Shield the page beneath it, leaving the
        // backdrop itself available to the host's picker dismissal handler.
        div().absolute().inset_0().occlude().child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    #[test]
    fn phone_dialogs_clear_the_home_indicator_without_adding_insets() {
        let rem = px(16. * super::super::tokens::SHORT_LANDSCAPE_DENSITY);
        let viewport = size(px(800.), px(360.));
        let floor = px(MEASURE_TOUCH_CONTENT_FLOOR);
        for picker in [false, true] {
            let layout = dialog_layout(viewport, Edges::default(), rem, picker, true);
            assert!(layout.short);
            assert_eq!(layout.inset, SPACE_S3);
            assert_eq!(layout.gap, SPACE_S2);
            assert_eq!(layout.max_height, viewport.height - 2. * floor);
        }

        let inside = Edges {
            bottom: SPACE_S2,
            ..Default::default()
        };
        let layout = dialog_layout(viewport, inside, rem, false, true);
        assert_eq!(layout.max_height, viewport.height - 2. * floor);

        let beyond = Edges {
            bottom: SPACE_S6,
            ..Default::default()
        };
        let layout = dialog_layout(viewport, beyond, rem, false, true);
        assert_eq!(layout.max_height, viewport.height - 2. * SPACE_S6);
    }

    #[test]
    fn only_a_short_touch_window_tightens_the_dialog() {
        let limit = size(px(900.), COMPACT_HEADER_HEIGHT);
        let rem = px(16. * super::super::tokens::SHORT_LANDSCAPE_DENSITY);
        assert!(dialog_layout(limit, Edges::default(), rem, false, true).short);

        let tablet = size(px(1280.), px(800.));
        let layout = dialog_layout(tablet, Edges::default(), px(16.), false, true);
        assert!(!layout.short);
        assert_eq!(layout.inset, SPACE_S6);
        assert_eq!(layout.stroke, STROKE_DIVIDER);

        let desktop = size(px(1280.), px(400.));
        let layout = dialog_layout(desktop, Edges::default(), px(16.), false, false);
        assert!(!layout.short);
        assert_eq!(layout.inset, SPACE_S4);
        assert_eq!(layout.max_height, desktop.height - 2. * SPACE_S4);
        assert_eq!(layout.stroke, Pixels::ZERO);
    }

    #[test]
    fn forms_follow_the_available_height_and_pickers_keep_their_dense_spacing() {
        let viewport = size(px(800.), COMPACT_HEADER_HEIGHT);
        let form = dialog_layout(viewport, Edges::default(), px(16.), false, false);
        assert_eq!(form.width, LAYOUT_DIALOG_WIDTH);
        assert_eq!(form.inset, SPACE_S6);
        assert_eq!(form.gap, SPACE_S6);

        let safe = Edges {
            bottom: px(1.),
            ..Default::default()
        };
        let short = dialog_layout(viewport, safe, px(16.), false, false);
        assert_eq!(short.inset, SPACE_S4);
        assert_eq!(short.gap, SPACE_S4);
        assert_eq!(short.max_height, viewport.height - 2. * (SPACE_S4 + px(1.)));

        let picker = dialog_layout(viewport, Edges::default(), px(16.), true, false);
        assert_eq!(picker.inset, SPACE_S4);
        assert_eq!(picker.gap, SPACE_S3);
    }

    #[test]
    fn scaled_dialog_stays_inside_asymmetric_insets_and_collapsed_windows() {
        let safe = Edges {
            left: px(30.),
            right: px(5.),
            ..Default::default()
        };
        let viewport = size(px(600.), px(360.));
        let layout = dialog_layout(viewport, safe, px(20.), false, false);
        assert_eq!(layout.width, viewport.width - 2. * (SPACE_S4 + safe.left));
        let tiny = dialog_layout(size(px(1.), px(1.)), safe, px(20.), false, true);
        assert_eq!(tiny.width, Pixels::ZERO);
        assert_eq!(tiny.max_height, Pixels::ZERO);
    }
}
