use gpui_kit::base::Dialog;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Role, StatefulInteractiveElement as _, Styled as _,
    Window, div,
};

use super::palette;
use super::tokens::{
    COMPACT_HEADER_HEIGHT, LAYOUT_DIALOG_WIDTH, MOTION_FAST, MOTION_NORMAL, RADIUS_NONE, SPACE_S2,
    SPACE_S3, SPACE_S4, SPACE_S6, STROKE_DIVIDER, TEXT_BODY, TEXT_H2, modal_shadow,
};

pub(crate) fn form_dialog(
    title: &'static str,
    focus: &FocusHandle,
    content: impl IntoElement,
    on_cancel: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) -> impl IntoElement {
    FormDialog::new(title, focus).render(content, on_cancel, window, cx)
}

pub(crate) struct FormDialog<'a> {
    title: &'static str,
    focus: &'a FocusHandle,
    before: Option<AnyElement>,
    after: Option<AnyElement>,
}

impl<'a> FormDialog<'a> {
    pub(crate) fn new(title: &'static str, focus: &'a FocusHandle) -> Self {
        Self {
            title,
            focus,
            before: None,
            after: None,
        }
    }

    pub(crate) fn leading(mut self, element: Option<impl IntoElement>) -> Self {
        self.before = element.map(IntoElement::into_any_element);
        self
    }

    pub(crate) fn trailing(mut self, element: impl IntoElement) -> Self {
        self.after = Some(element.into_any_element());
        self
    }

    pub(crate) fn render(
        self,
        content: impl IntoElement,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
        window: &Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let viewport = window.viewport_size();
        let inset = if cfg!(target_os = "android") && viewport.height < COMPACT_HEADER_HEIGHT {
            SPACE_S4
        } else {
            SPACE_S6
        };
        Dialog::new(cx)
            .accessibility_label(self.title)
            .focus_handle(self.focus.clone())
            .close_on_backdrop_press(false)
            // The active control owns Enter.
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .on_close(move |_, window, cx| on_cancel(window, cx))
            .backdrop(div().size_full().occlude().bg(colors.scrim).with_animation(
                "form-dialog-scrim",
                Animation::new(MOTION_FAST).with_easing(super::motion::ease_out),
                |scrim, t| scrim.opacity(0.5 + 0.5 * t),
            ))
            .popup(
                TEXT_BODY
                    .apply(
                        div()
                            .id("form-dialog-panel")
                            .occlude()
                            .w(LAYOUT_DIALOG_WIDTH)
                            .max_w((viewport.width - 2. * inset).max(Pixels::ZERO))
                            .max_h((viewport.height - 2. * inset).max(Pixels::ZERO))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(inset)
                            .p(inset)
                            .border(STROKE_DIVIDER)
                            .border_color(colors.border)
                            .rounded(RADIUS_NONE)
                            .bg(colors.surface_raised)
                            .text_color(colors.text)
                            .shadow(vec![modal_shadow(colors.shadow)])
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
                    )
                    .with_animation(
                        "form-dialog-enter",
                        Animation::new(MOTION_NORMAL),
                        |panel, t| {
                            panel
                                .relative()
                                .top(SPACE_S2 * super::motion::settle_offset(t))
                                .opacity(0.8 + 0.2 * super::motion::ease_out(t))
                        },
                    ),
            )
    }
}
