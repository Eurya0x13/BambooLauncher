mod fit;
mod motion;

use gpui_kit::base::Dialog;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, Edges, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Role, ScrollHandle,
    SharedString, Size, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::tokens::{
    COMPACT_HEADER_HEIGHT, LAYOUT_ALERT_WIDTH, LAYOUT_DIALOG_WIDTH, MEASURE_COMPACT_CONTENT_FLOOR,
    MOTION_FADE_IN, RADIUS_DIALOG, RADIUS_PANEL, SPACE_S1, SPACE_S2, SPACE_S3, SPACE_S4, SPACE_S6,
    STROKE_DIVIDER, TEXT_BODY, TEXT_NAV_TITLE, modal_shadow, short_landscape, ui_length,
};
use super::{Continuous, Curve, elastic_scroll, elastic_viewport, palette};

struct DialogLayout {
    width: Pixels,
    available: Pixels,
    max_height: Pixels,
    inset: Pixels,
    gap: Pixels,
    /// The outline takes its width from the content in short windows.
    stroke: Pixels,
    #[cfg(test)]
    short: bool,
}

fn dialog_layout(
    viewport: Size<Pixels>,
    safe: Edges<Pixels>,
    rem: Pixels,
    picker: bool,
) -> DialogLayout {
    // The modal host centers on the full surface. Mirror the larger inset
    // so even an asymmetric camera cutout leaves the close button reachable.
    let edge = safe.top.max(safe.bottom);
    let width = viewport.width - 2. * safe.left.max(safe.right);
    let height = viewport.height - 2. * edge;
    let compact = height < ui_length(COMPACT_HEADER_HEIGHT).to_pixels(rem);

    // Match the safe viewport used to calculate landscape density.
    let short = short_landscape(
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
        SPACE_S4
    };

    // The floor counts from the screen edge, so a physical inset is part of it.
    let margin = if short {
        (px(MEASURE_COMPACT_CONTENT_FLOOR) - edge).max(Pixels::ZERO)
    } else {
        inset
    };

    let available = (width - 2. * inset).max(Pixels::ZERO);
    DialogLayout {
        width: ui_length(LAYOUT_DIALOG_WIDTH).to_pixels(rem).min(available),
        available,
        max_height: (height - 2. * margin).max(Pixels::ZERO),
        inset,
        gap,
        stroke: if short || compact {
            STROKE_DIVIDER
        } else {
            Pixels::ZERO
        },
        #[cfg(test)]
        short,
    }
}

impl DialogLayout {
    fn reserve(&mut self, size: Size<Pixels>, rem: Pixels) {
        self.width = ui_length(size.width).to_pixels(rem).min(self.available);
        self.max_height = ui_length(size.height).to_pixels(rem).min(self.max_height);
    }
}

/// A pending body is positioned by the panel, outside the scroll viewport.
pub enum FormBody {
    Loading(&'static str),
    Content(AnyElement),
}

impl<T: IntoElement> From<T> for FormBody {
    fn from(content: T) -> Self {
        Self::Content(content.into_any_element())
    }
}

pub struct FormDialog<'a> {
    title: SharedString,
    focus: &'a FocusHandle,
    scroll: Option<&'a ScrollHandle>,
    subtitle: Option<SharedString>,
    before: Option<AnyElement>,
    after: Option<AnyElement>,
    exit: f32,
    after_exit: Option<motion::Completion>,
    picker: bool,
    alert: bool,
    reserved_size: Option<Size<Pixels>>,
    fit_height: Option<Pixels>,
    footer: Option<AnyElement>,
}

impl<'a> FormDialog<'a> {
    pub fn new(title: impl Into<SharedString>, focus: &'a FocusHandle) -> Self {
        Self {
            title: title.into(),
            focus,
            scroll: None,
            subtitle: None,
            before: None,
            after: None,
            exit: 0.,
            after_exit: None,
            picker: false,
            alert: false,
            reserved_size: None,
            fit_height: None,
            footer: None,
        }
    }

    /// A single question reads better in a narrower panel.
    pub fn alert(mut self, alert: bool) -> Self {
        self.alert = alert;
        self
    }

    /// Allocate the same frame before and after asynchronous content arrives.
    /// Only the scrollable body yields space to the header and footer on a short screen.
    pub fn reserve_size(mut self, size: Size<Pixels>) -> Self {
        self.reserved_size = Some(size);
        self
    }

    /// Start at this logical height and follow measured content up to the reserved limit.
    pub fn fit_height(mut self, min_height: Pixels) -> Self {
        self.fit_height = Some(min_height);
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Fade in one resolved slot without changing its measured size or replaying the dialog.
    pub fn reveal(id: &'static str, content: Div, cx: &App) -> AnyElement {
        if cx.reduce_motion() {
            return content.into_any_element();
        }
        content
            .with_animation(id, Animation::new(MOTION_FADE_IN), |el, t| {
                el.opacity(super::spring_phase(t))
            })
            .into_any_element()
    }

    /// A pending section within an otherwise interactive dialog.
    pub fn loading_row(id: &'static str, message: &'static str, cx: &App) -> gpui_kit::Div {
        div()
            .flex_none()
            .child(super::controls::loading_status(id, message, cx))
    }

    pub fn picker(mut self) -> Self {
        self.picker = true;
        self
    }

    /// Let the caller restore or reset the body without nesting another scroll view.
    pub fn track_scroll(mut self, scroll: &'a ScrollHandle) -> Self {
        self.scroll = Some(scroll);
        self
    }

    pub fn exit_progress(mut self, progress: f32) -> Self {
        self.exit = progress;
        self
    }

    /// Keep a closing dialog mounted and inert until its own motion settles.
    /// The owner checks the presentation identity before releasing state and focus.
    pub fn closing(mut self, done: impl FnOnce(&mut Window, &mut App) + 'static) -> Self {
        self.after_exit = Some(Box::new(done));
        self
    }

    pub fn subtitle(mut self, text: impl Into<SharedString>) -> Self {
        self.subtitle = Some(text.into());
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

        let rem = window.rem_size();
        let mut layout = dialog_layout(window.viewport_size(), safe, rem, self.picker);
        if let Some(size) = self.reserved_size {
            layout.reserve(size, rem);
        }
        if self.alert {
            layout.width = layout
                .width
                .min(ui_length(LAYOUT_ALERT_WIDTH).to_pixels(rem));
        }
        layout
    }

    /// Available row width after padding and the safe area.
    pub fn content_width(&self, window: &Window) -> Pixels {
        let layout = self.layout(window);
        (layout.width - 2. * (layout.inset + layout.stroke)).max(Pixels::ZERO)
    }

    pub fn render(
        self,
        content: impl Into<FormBody>,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
        window: &Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let closing = self.exit > 0. || self.after_exit.is_some();
        let layout = self.layout(window);
        let compact = layout.stroke > Pixels::ZERO;
        let (radius, curve) = if compact {
            (RADIUS_PANEL, Curve::Panel)
        } else {
            (RADIUS_DIALOG, Curve::Uniform(RADIUS_DIALOG))
        };
        let content = content.into();
        let bottom = if self.footer.is_some() {
            SPACE_S1
        } else {
            layout.inset
        };
        let fit = self.fit_height.map(|min| {
            fit::Fit::new(
                ui_length(min).to_pixels(window.rem_size()),
                layout.max_height,
                matches!(&content, FormBody::Content(_)).then_some(SPACE_S1 + bottom),
            )
        });
        let panel = div()
            .id("form-dialog-panel")
            .occlude()
            .max_h(layout.max_height)
            .when(self.reserved_size.is_some() && fit.is_none(), |panel| {
                panel.h(layout.max_height)
            })
            .flex()
            .flex_col()
            .rounded(radius)
            .text_color(colors.text)
            .shadow(vec![modal_shadow(colors.shadow)])
            .bg(colors.floating_surface())
            .g2(curve);

        let footer = self.footer.map(|content| {
            div()
                .flex_shrink_0()
                .px(layout.inset)
                .pt(layout.gap)
                .pb(layout.inset)
                .child(content)
                .when_some(fit.as_ref(), |el, fit| fit.measure(el))
        });
        let title = div()
            .id("form-dialog-title")
            .role(Role::Heading)
            .aria_level(2)
            .child(self.title.clone());
        let title = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                TEXT_NAV_TITLE.apply_title(title.when(self.subtitle.is_some(), |t| t.truncate())),
            )
            .children(self.subtitle.map(|text| {
                super::tokens::TEXT_CAPTION
                    .apply(div().truncate())
                    .text_color(colors.text_muted)
                    .child(text)
            }));
        // The title and the close button stay put while a long body scrolls below them.
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(SPACE_S3)
            .px(layout.inset)
            .pt(layout.inset)
            .pb(layout.gap - SPACE_S1)
            .children(self.before)
            .child(TEXT_NAV_TITLE.label_group(title, &self.title))
            .children(self.after)
            .when_some(fit.as_ref(), |el, fit| fit.measure(el));
        let panel = match content {
            FormBody::Loading(message) => {
                // Give both sides the same share, even when one has no controls.
                // Their intrinsic minimums protect the actions in a short window.
                let side = || div().flex().flex_col().flex_1();
                panel
                    .child(side().child(header))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .px(layout.inset)
                            .py(SPACE_S1)
                            .child(Self::loading_row("dialog-loading", message, cx)),
                    )
                    .child(side().justify_end().children(footer))
            }
            FormBody::Content(content) => {
                // Measure a non-shrinking child, never the constrained scroll viewport.
                let content = match &fit {
                    Some(fit) => fit
                        .measure(
                            div()
                                .flex_none()
                                .my(gpui_kit::Length::Auto)
                                .w_full()
                                .child(content),
                        )
                        .into_any_element(),
                    None => content,
                };
                let body = div()
                    .id("form-dialog-body")
                    .when(self.reserved_size.is_some() || fit.is_some(), |body| {
                        body.flex_1()
                    })
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .px(layout.inset)
                    // Leave room for the focus ring of the first control inside the scroll clip.
                    .pt(SPACE_S1)
                    .pb(bottom)
                    .child(content);
                let body = match self.scroll {
                    Some(scroll) => {
                        elastic_scroll(scroll, body.overflow_y_scroll().track_scroll(scroll))
                            .into_any_element()
                    }
                    None => elastic_viewport(body).into_any_element(),
                };
                panel.child(header).child(body).children(footer)
            }
        };
        let on_cancel = std::rc::Rc::new(on_cancel);
        let scrim = div()
            .size_full()
            .bg(colors.scrim)
            .when(self.picker && !closing, |scrim| {
                let dismiss = on_cancel.clone();
                scrim.child(
                    gpui_kit::canvas(
                        |bounds, window, _| {
                            window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal)
                        },
                        move |_, hit, window, _| {
                            crate::pointer::hold_and_menu::backdrop(
                                &hit,
                                window,
                                |event, _, cx| {
                                    !event.has_expanded_target()
                                        && !gpui_kit::base::GlobalState::is_in_deferred_context(cx)
                                },
                                move |window, cx| dismiss(window, cx),
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            });
        let dialog = Dialog::new(cx)
            .accessibility_label(self.title.clone())
            .focus_handle(self.focus.clone())
            .close_on_escape(!closing)
            .close_on_backdrop_press(false)
            // The active control owns Enter.
            .on_ok(move |_, _, cx| {
                if !closing {
                    cx.propagate();
                }
                false
            })
            .on_close(move |_, window, cx| {
                if !closing {
                    on_cancel(window, cx);
                }
            });
        let dialog = motion::Surface {
            host: dialog,
            focus: self.focus.clone(),
            panel: TEXT_BODY.apply(panel),
            fit,
            backdrop: scrim,
            width: layout.width,
            available: layout.available,
            closing,
            force_end: self.exit >= 1.,
            after_exit: self.after_exit,
        };

        // GPUI defers the dialog. Shield the page until the last exit frame.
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
        let floor = px(MEASURE_COMPACT_CONTENT_FLOOR);
        for picker in [false, true] {
            let layout = dialog_layout(viewport, Edges::default(), rem, picker);
            assert!(layout.short);
            assert_eq!(layout.inset, SPACE_S3);
            assert_eq!(layout.gap, SPACE_S2);
            assert_eq!(layout.max_height, viewport.height - 2. * floor);
        }

        let inside = Edges {
            bottom: SPACE_S2,
            ..Default::default()
        };
        let layout = dialog_layout(viewport, inside, rem, false);
        assert_eq!(layout.max_height, viewport.height - 2. * floor);

        let beyond = Edges {
            bottom: SPACE_S6,
            ..Default::default()
        };
        let layout = dialog_layout(viewport, beyond, rem, false);
        assert_eq!(layout.max_height, viewport.height - 2. * SPACE_S6);
    }

    #[test]
    fn reserved_frame_scales_once_and_yields_to_the_safe_viewport() {
        use super::super::tokens::{LAYOUT_PROJECT_HEIGHT, LAYOUT_PROJECT_WIDTH};

        let project = size(LAYOUT_PROJECT_WIDTH, LAYOUT_PROJECT_HEIGHT);
        let rem = px(20.);
        let mut wide = dialog_layout(size(px(1440.), px(900.)), Edges::default(), rem, true);
        wide.reserve(project, rem);
        assert_eq!(wide.width, project.width * 1.25);
        assert_eq!(wide.max_height, project.height * 1.25);

        let safe = Edges {
            top: px(34.),
            right: px(30.),
            ..Default::default()
        };
        let viewport = size(px(800.), px(360.));
        let mut short = dialog_layout(viewport, safe, rem, true);
        short.reserve(project, rem);
        assert_eq!(
            short.width,
            viewport.width - 2. * (safe.right + short.inset)
        );
        assert_eq!(short.max_height, viewport.height - 2. * safe.top);
    }

    #[test]
    fn only_a_short_landscape_window_tightens_the_dialog() {
        let limit = size(px(900.), COMPACT_HEADER_HEIGHT);
        let rem = px(16. * super::super::tokens::SHORT_LANDSCAPE_DENSITY);
        assert!(dialog_layout(limit, Edges::default(), rem, false).short);

        let tablet = size(px(1280.), px(800.));
        let layout = dialog_layout(tablet, Edges::default(), px(16.), false);
        assert!(!layout.short);
        assert_eq!(layout.inset, SPACE_S6);
        assert_eq!(layout.stroke, Pixels::ZERO);

        let desktop = size(px(1280.), px(400.));
        let layout = dialog_layout(desktop, Edges::default(), px(16.), false);
        assert!(layout.short);
        assert_eq!(layout.inset, SPACE_S3);
        assert_eq!(
            layout.max_height,
            desktop.height - 2. * px(MEASURE_COMPACT_CONTENT_FLOOR)
        );
        assert_eq!(layout.stroke, STROKE_DIVIDER);
    }

    #[test]
    fn forms_follow_the_available_height_and_pickers_keep_their_dense_spacing() {
        let viewport = size(px(800.), COMPACT_HEADER_HEIGHT + px(2.));
        let form = dialog_layout(viewport, Edges::default(), px(16.), false);
        assert_eq!(form.width, LAYOUT_DIALOG_WIDTH);
        assert_eq!(form.inset, SPACE_S6);
        assert_eq!(form.gap, SPACE_S4);

        let safe = Edges {
            bottom: px(1.5),
            ..Default::default()
        };
        let short = dialog_layout(viewport, safe, px(16.), false);
        assert_eq!(short.inset, SPACE_S4);
        assert_eq!(short.gap, SPACE_S4);
        assert_eq!(
            short.max_height,
            viewport.height - 2. * (SPACE_S4 + px(1.5))
        );

        let picker = dialog_layout(viewport, Edges::default(), px(16.), true);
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
        let layout = dialog_layout(viewport, safe, px(20.), false);
        assert_eq!(layout.width, viewport.width - 2. * (SPACE_S3 + safe.left));
        let tiny = dialog_layout(size(px(1.), px(1.)), safe, px(20.), false);
        assert_eq!(tiny.width, Pixels::ZERO);
        assert_eq!(tiny.max_height, Pixels::ZERO);
    }
}
