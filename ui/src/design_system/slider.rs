use gpui_kit::base::{
    is_mobile,
    slider::{Slider, SliderIndicator, SliderState, SliderThumb, SliderTrack},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FocusHandle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div, relative,
};

use super::{controls::focus_outline, palette, tokens::*};

pub(crate) fn square_slider(
    state: &Entity<SliderState>,
    focus: &FocusHandle,
    label: impl Into<SharedString>,
) -> impl IntoElement {
    SquareSlider {
        state: state.clone(),
        focus: focus.clone(),
        label: label.into(),
    }
}

#[derive(IntoElement)]
struct SquareSlider {
    state: Entity<SliderState>,
    focus: FocusHandle,
    label: SharedString,
}

impl RenderOnce for SquareSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let position = relative(self.state.read(cx).percentage().end);
        let focus = self.focus.clone();
        let focused = focus.is_focused(window);
        let thumb = SliderThumb::new(&self.state)
            .capture_any_mouse_down(move |event, window, cx| {
                if event.button == MouseButton::Left {
                    focus.focus(window, cx);
                }
            })
            .absolute()
            .left(position)
            .ml(-(SLIDER_THUMB_SIZE / 2.))
            .top((LINEAR_TRACK_HEIGHT - SLIDER_THUMB_SIZE) / 2.)
            .size(SLIDER_THUMB_SIZE)
            .bg(colors.memory_used)
            .border(STROKE_CONTROL)
            .border_color(colors.border_control)
            .when(focused, |thumb| {
                thumb
                    .bg(colors.surface)
                    .border_color(colors.focus_ring)
                    .child(focus_outline(colors.focus_ring))
            });
        let track = div()
            .absolute()
            .inset_0()
            .bg(colors.surface_hover)
            .border(STROKE_CONTROL)
            .border_color(colors.border_control)
            .child(div().h_full().w(position).bg(colors.memory_used));
        let indicator = SliderIndicator::new(&self.state)
            .relative()
            .w_full()
            .h(LINEAR_TRACK_HEIGHT)
            .child(track)
            .child(thumb);
        Slider::new(&self.state)
            .track_focus(&self.focus)
            .accessibility_label(self.label)
            .w_full()
            .child(
                SliderTrack::new(&self.state)
                    .flex()
                    .items_center()
                    .w_full()
                    .capture_any_mouse_down(move |event, window, cx| {
                        if event.button == MouseButton::Left {
                            self.focus.focus(window, cx);
                        }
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
