use gpui_kit::base::{
    is_mobile,
    slider::{Slider, SliderIndicator, SliderState, SliderThumb, SliderTrack},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, BoxShadow, Entity, FocusHandle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, point, px, relative,
};

use std::time::Duration;

use super::{Appearance, Continuous, Curve, controls::focus_outline, palette, press, tokens::*};

pub fn square_slider(
    state: &Entity<SliderState>,
    focus: &FocusHandle,
    label: impl Into<SharedString>,
) -> SquareSlider {
    SquareSlider {
        state: state.clone(),
        #[cfg(target_os = "android")]
        focus: focus.clone(),
        #[cfg(not(target_os = "android"))]
        focus: focus.clone().tab_stop(true),
        label: label.into(),
        disabled: false,
    }
}

#[derive(IntoElement)]
pub struct SquareSlider {
    state: Entity<SliderState>,
    focus: FocusHandle,
    label: SharedString,
    disabled: bool,
}

impl SquareSlider {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for SquareSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let position = relative(self.state.read(cx).percentage().end);
        let focus = self.focus.clone();
        let disabled = self.disabled;
        let (motion, sensor) = press::feedback(
            ("slider-motion", self.state.entity_id()).into(),
            Duration::from_millis(220),
            cx.reduce_motion(),
            window,
            cx,
        );
        let lift = if disabled {
            0.
        } else {
            (motion.hover * 0.65 + motion.depth.max(0.) * 0.6).min(1.)
        };

        let paint = |color: gpui_kit::Hsla| {
            if disabled {
                // Blend against the panel first so the track cannot show through the thumb.
                colors.surface.blend(color.opacity(0.45))
            } else {
                color
            }
        };

        let fill = colors.accent;
        let track_color = match Appearance::current(cx) {
            Appearance::Light => colors.surface_pressed,
            Appearance::Dark => colors.surface.blend(colors.surface_selected.opacity(0.8)),
        };
        let focused = !disabled
            && focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let thumb_size = px(5.) + px(1.5 * lift);
        let height = px(14.);
        let grip = px(28.) + px(2. * lift);
        let thumb = SliderThumb::new(&self.state)
            .disabled(disabled)
            .when(!disabled, |thumb| {
                thumb.capture_any_mouse_down(move |event, window, cx| {
                    if event.button == MouseButton::Left {
                        focus.focus(window, cx);
                    }
                })
            })
            .absolute()
            .left(position)
            .ml(-(thumb_size / 2.))
            .top((height - grip) / 2.)
            .w(thumb_size)
            .h(grip)
            .rounded(RADIUS_GRIP)
            .bg(paint(colors.text))
            .when(!cfg!(target_os = "android"), |thumb| {
                thumb.g2(Curve::Uniform(RADIUS_GRIP))
            })
            .when(lift > 0.02, |thumb| {
                thumb.shadow(vec![BoxShadow {
                    color: colors.shadow.opacity(0.18 * lift),
                    offset: point(px(0.), px(2. * lift)),
                    blur_radius: px(4. * lift),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .when(focused, |thumb| {
                let ring = focus_outline(colors.focus_ring).when_else(
                    cfg!(target_os = "android"),
                    |ring| ring.rounded_full(),
                    |ring| ring.g2_stroke(Curve::Uniform(RADIUS_GRIP).focus_ring(), STROKE_FOCUS),
                );
                thumb.child(ring)
            });
        let band = |color| {
            div().bg(paint(color)).when_else(
                cfg!(target_os = "android"),
                |band| band.rounded(RADIUS_TRACK),
                |band| band.g2(Curve::Uniform(RADIUS_TRACK)),
            )
        };
        let track = band(track_color)
            .absolute()
            .inset_0()
            .child(band(fill).h_full().w(position));
        let indicator = SliderIndicator::new(&self.state)
            .relative()
            .w_full()
            .h(height)
            .child(track)
            .child(thumb);

        Slider::new(&self.state)
            .disabled(disabled)
            .when(!disabled, |slider| slider.track_focus(&self.focus))
            .accessibility_label(self.label)
            .w_full()
            .child(
                SliderTrack::new(&self.state)
                    .disabled(disabled)
                    .relative()
                    .flex()
                    .items_center()
                    .w_full()
                    .when(!disabled, |track| {
                        track
                            .cursor_pointer()
                            .capture_any_mouse_down(move |event, window, cx| {
                                if event.button == MouseButton::Left {
                                    self.focus.focus(window, cx);
                                }
                            })
                    })
                    .when_else(
                        is_mobile(),
                        |track| track.h(CONTROL_ANDROID_MIN_TARGET_DP),
                        |track| track.h(ui_length(BUTTON_MEDIUM)),
                    )
                    .child(sensor)
                    .child(indicator),
            )
    }
}
