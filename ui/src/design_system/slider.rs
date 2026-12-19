use gpui_kit::base::{
    is_mobile,
    slider::{Slider, SliderIndicator, SliderState, SliderThumb, SliderTrack},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FocusHandle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, relative,
};

use super::{Appearance, controls::focus_outline, palette, tokens::*};

pub(crate) fn square_slider(
    state: &Entity<SliderState>,
    focus: &FocusHandle,
    label: impl Into<SharedString>,
) -> SquareSlider {
    SquareSlider {
        state: state.clone(),
        focus: focus.clone(),
        label: label.into(),
        disabled: false,
    }
}

#[derive(IntoElement)]
pub(crate) struct SquareSlider {
    state: Entity<SliderState>,
    focus: FocusHandle,
    label: SharedString,
    disabled: bool,
}

impl SquareSlider {
    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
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

        let paint = |color: gpui_kit::Hsla| {
            if disabled {
                // Blend against the panel first so the track cannot show through the thumb.
                colors.surface.blend(color.opacity(0.45))
            } else {
                color
            }
        };

        let fill = colors.memory_used;
        let (track_color, border_color) = match Appearance::current(cx) {
            Appearance::Light => (colors.surface_pressed, colors.border_control),
            Appearance::Dark => (
                colors.surface.blend(colors.surface_selected.opacity(0.8)),
                colors.border_control.blend(fill.opacity(0.45)),
            ),
        };
        let focused = !disabled
            && focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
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
            .ml(-(SLIDER_THUMB_SIZE / 2.))
            .top((LINEAR_TRACK_HEIGHT - SLIDER_THUMB_SIZE) / 2.)
            .size(SLIDER_THUMB_SIZE)
            .bg(paint(fill))
            .when(focused, |thumb| {
                thumb.child(focus_outline(colors.focus_ring))
            });
        let track = div()
            .absolute()
            .inset_0()
            .bg(paint(track_color))
            .border(STROKE_CONTROL)
            .border_color(paint(border_color))
            .child(div().h_full().w(position).bg(paint(fill)));
        let indicator = SliderIndicator::new(&self.state)
            .relative()
            .w_full()
            .h(LINEAR_TRACK_HEIGHT)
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
                    .flex()
                    .items_center()
                    .w_full()
                    .when(!disabled, |track| {
                        track.capture_any_mouse_down(move |event, window, cx| {
                            if event.button == MouseButton::Left {
                                self.focus.focus(window, cx);
                            }
                        })
                    })
                    .h(if is_mobile() {
                        CONTROL_ANDROID_MIN_TARGET_DP
                    } else {
                        BUTTON_MEDIUM
                    })
                    .child(indicator),
            )
    }
}
