use gpui_kit::base::Dialog;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::tokens::{
    COMPACT_HEADER_HEIGHT, LAYOUT_DIALOG_WIDTH, MOTION_FAST, MOTION_NORMAL, RADIUS_FLOATING,
    SPACE_S2, SPACE_S3, SPACE_S4, SPACE_S6, STROKE_DIVIDER, TEXT_BODY, TEXT_H2, modal_shadow,
};
use super::{Continuous, Curve, palette};

pub fn form_dialog(
    title: &'static str,
    focus: &FocusHandle,
    content: impl IntoElement,
    on_cancel: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) -> impl IntoElement {
    FormDialog::new(title, focus).render(content, on_cancel, window, cx)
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

    pub fn render(
        self,
        content: impl IntoElement,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
        window: &Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let exit = self.exit;
        let viewport = window.viewport_size();

        // Desktop forms share the picker geometry. Only pickers dismiss on backdrop press.
        let sheet = self.picker || !cfg!(target_os = "android");
        let inset =
            if sheet || cfg!(target_os = "android") && viewport.height < COMPACT_HEADER_HEIGHT {
                SPACE_S4
            } else {
                SPACE_S6
            };
        let width = if sheet {
            super::tokens::ui_length(LAYOUT_DIALOG_WIDTH).to_pixels(window.rem_size())
        } else {
            LAYOUT_DIALOG_WIDTH
        };
        // `g2_stroke` paints any visible border color, even around a border of zero width.
        let (outline, stroke) = if sheet && cfg!(target_os = "android") {
            (gpui_kit::transparent_black(), Pixels::ZERO)
        } else {
            (colors.border, STROKE_DIVIDER)
        };
        let shadow_radius = if cfg!(target_os = "android") {
            RADIUS_FLOATING
        } else {
            gpui_kit::px(17.)
        };
        let enter = if cfg!(target_os = "android") {
            MOTION_NORMAL
        } else {
            std::time::Duration::from_millis(180)
        };

        // Dialogs are centered on the full surface. Mirror the larger inset so
        // even an asymmetric camera cutout leaves the close button reachable.
        #[cfg(target_os = "android")]
        let (horizontal, vertical) = {
            let (safe, _) = crate::android_insets::logical(window);
            (
                inset + safe.left.max(safe.right),
                inset + safe.top.max(safe.bottom),
            )
        };
        #[cfg(not(target_os = "android"))]
        let (horizontal, vertical) = (inset, inset);

        // The picker shields the window below the dialog. Keep its scrim transparent
        // to hit testing so the dialog's backdrop can handle the press.
        let scrim = div().size_full().bg(colors.scrim);
        let scrim = if self.picker && !cfg!(target_os = "android") {
            scrim
        } else {
            scrim.occlude()
        };

        Dialog::new(cx)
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
                        div()
                            .id("form-dialog-panel")
                            .occlude()
                            .w(width)
                            .max_w((viewport.width - 2. * horizontal).max(Pixels::ZERO))
                            .max_h((viewport.height - 2. * vertical).max(Pixels::ZERO))
                            .flex()
                            .flex_col()
                            .border(if sheet { Pixels::ZERO } else { STROKE_DIVIDER })
                            .border_color(outline)
                            .rounded(shadow_radius)
                            .bg(if sheet {
                                colors.floating_surface()
                            } else {
                                colors.surface_raised
                            })
                            .text_color(colors.text)
                            .shadow(vec![modal_shadow(colors.shadow)])
                            .g2_stroke(Curve::Floating, stroke)
                            .child(
                                div()
                                    .id("form-dialog-body")
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(if sheet { SPACE_S3 } else { inset })
                                    .p(inset)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap(SPACE_S3)
                                            .children(self.before)
                                            .child(
                                                TEXT_H2.apply(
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
                        Animation::new(enter).with_easing(super::spring_progress),
                        move |panel, t| {
                            panel
                                .relative()
                                .top(SPACE_S2 * (1. - t + exit))
                                .opacity((0.38 + 0.62 * t) * (1. - exit))
                        },
                    ),
            )
    }
}
