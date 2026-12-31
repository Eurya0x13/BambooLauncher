mod gesture;
mod motion;

use std::{cell::Cell, rc::Rc, time::Instant};

use gpui_kit::base::{
    LayoutDirection,
    slider::{Slider, SliderState, SliderValue},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Entity, FocusHandle, Hsla, IntoElement, ParentElement as _, Pixels, RenderOnce,
    SharedString, Styled as _, Subscription, Window, canvas, div, fill, point, relative, size,
};

use super::{Continuous as _, Curve, controls::focus_outline, palette, tokens::*};

/// A split track with a vertical handle. The full track remains draggable.
pub fn square_slider(
    state: &Entity<SliderState>,
    focus: &FocusHandle,
    label: impl Into<SharedString>,
) -> SquareSlider {
    SquareSlider {
        state: state.clone(),
        focus: focus.clone().tab_stop(true),
        label: label.into(),
        disabled: false,
        committed: None,
    }
}

#[derive(IntoElement)]
pub struct SquareSlider {
    state: Entity<SliderState>,
    focus: FocusHandle,
    label: SharedString,
    disabled: bool,
    committed: Option<f32>,
}

impl SquareSlider {
    /// Keep the digit wheels with the slider across row reordering and language changes.
    pub fn readout(&self, value: String, cx: &App) -> super::content::text::InlineText {
        let key = ("slider-readout", self.state.entity_id());
        let fraction = self.state.read(cx).percentage().end.clamp(0., 1.);
        // Nonnegative float bits preserve ordering, including fractional steps like 0.5 dp.
        let order = u64::from(fraction.to_bits());
        super::content::text::InlineText::new(key).number_in("value", value, order)
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn height(window: &Window) -> Pixels {
        ui_length(SLIDER_HANDLE_HEIGHT)
            .to_pixels(window.rem_size())
            .max(CONTROL_TOUCH_MIN_TARGET)
    }

    /// Single-value sliders that only commit on Release supply the saved
    /// setting here. Interrupted previews are discarded without emitting Release.
    pub fn commit_on_release(mut self, value: f32) -> Self {
        self.committed = Some(value);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

fn handle_width(depth: f32) -> Pixels {
    SLIDER_HANDLE_WIDTH + (SLIDER_HANDLE_PRESSED_WIDTH - SLIDER_HANDLE_WIDTH) * depth.clamp(0., 1.)
}

/// A dense or continuous range only needs the end stops. Bound the work by available space
/// before converting a caller-supplied step count to an integer.
fn stop_intervals(steps: f32, width: Pixels, radius: Pixels, dot: Pixels) -> usize {
    let count = steps.round();
    if steps.is_finite()
        && count > 1.
        && (steps - count).abs() < 0.001
        && width >= (radius + dot * 2.) * count
    {
        count as usize
    } else {
        1
    }
}

fn segments(width: Pixels, center: Pixels, clearance: Pixels) -> [Pixels; 2] {
    [
        (center - clearance).max(Pixels::ZERO),
        (width - center - clearance).max(Pixels::ZERO),
    ]
}

fn rail(position: f32, steps: f32, handle: Pixels, left: Hsla, right: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scaled = |length| ui_length(length).to_pixels(window.rem_size());
            let inside = scaled(SLIDER_TRACK_INSIDE_RADIUS);
            let clearance = scaled(SLIDER_HANDLE_GAP + handle - SLIDER_HANDLE_WIDTH / 2.);
            let dot = scaled(SLIDER_STOP_SIZE);
            let width = bounds.size.width;
            let height = bounds.size.height;
            let radius = height / 2.;
            let center = width * position;
            let [before, after] = segments(width, center, clearance);

            for (length, start, end, x, color) in [
                (before, radius, inside, bounds.left(), left),
                (after, inside, radius, bounds.right() - after, right),
            ] {
                if length <= Pixels::ZERO {
                    continue;
                }
                let rect = Bounds::new(point(x, bounds.top()), size(length, height));
                Curve::Rail(start, end).paint(rect, color, window);
            }

            if width < height + dot {
                return;
            }
            let intervals = stop_intervals(steps, width, radius, dot);
            for i in 0..=intervals {
                let x = if i == 0 {
                    radius
                } else if i == intervals {
                    width - radius
                } else {
                    width * (i as f32 / intervals as f32)
                };
                // Stops approaching the moving gap shrink before either edge could be clipped.
                let room = (center - x).abs() - clearance;
                let diameter = (room - dot / 2.).max(Pixels::ZERO).min(dot);
                if diameter > Pixels::ZERO {
                    let color = if x < center { right } else { left };
                    let origin = bounds.origin + point(x - diameter / 2., radius - diameter / 2.);
                    let mark = Bounds::new(origin, size(diameter, diameter));
                    window.paint_quad(fill(mark, color).corner_radii(diameter / 2.));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

struct Mounted {
    motion: Rc<Cell<motion::Motion>>,
    _watch: Option<[Subscription; 2]>,
}

impl Mounted {
    fn interrupt(&self) -> bool {
        let mut motion = self.motion.get();
        let interrupted = motion.interrupt();
        self.motion.set(motion);
        interrupted
    }
}

impl RenderOnce for SquareSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let rtl = LayoutDirection::global(cx).is_rtl();
        let amount = self.state.read(cx).percentage().end.clamp(0., 1.);
        let disabled = self.disabled;
        let reduce = cx.reduce_motion();
        let now = Instant::now();
        let key = ("slider-motion", self.state.entity_id());
        let keyed = window.use_keyed_state(key, cx, |window, cx| {
            let watch = self.committed.map(|_| {
                let blur = cx.on_blur(&self.focus, window, |state: &mut Mounted, _, cx| {
                    if state.interrupt() {
                        cx.notify();
                    }
                });
                let active =
                    cx.observe_window_activation(window, |state: &mut Mounted, window, cx| {
                        if !window.is_window_active() && state.interrupt() {
                            cx.notify();
                        }
                    });
                [blur, active]
            });
            Mounted {
                motion: Rc::new(Cell::new(motion::Motion::new(amount, now))),
                _watch: watch,
            }
        });
        let shared = keyed.read(cx).motion.clone();
        let mut motion = shared.get();
        let inactive = disabled || !window.is_window_active();
        if inactive {
            motion.interrupt();
        }
        if let SliderValue::Single(value) = self.state.read(cx).value()
            && let Some(saved) = motion.restore(self.committed, value)
        {
            self.state
                .update(cx, |state, cx| state.set_value(saved, window, cx));
            // A readout above the slider may already have rendered this frame.
            window.request_animation_frame();
        }
        let state = self.state.read(cx);
        let steps = (state.max_value() - state.min_value()) / state.step_value();
        let amount = state.percentage().end.clamp(0., 1.);
        if inactive {
            motion = motion::Motion::new(amount, now);
        } else if motion.advance(amount, now, reduce) {
            window.request_animation_frame();
        }
        shared.set(motion);
        let pose = motion.pose(rtl);
        let position = pose.position;
        let width = handle_width(pose.depth);
        let (track, fill) = if disabled {
            (
                colors.surface.blend(colors.text.opacity(0.12)),
                colors.surface.blend(colors.text.opacity(0.38)),
            )
        } else {
            (colors.secondary_container, colors.accent)
        };
        let focused = !disabled
            && self.focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());

        let stretch = 0.14 * pose.rate;
        let handle = width * (1. + stretch) * (1. + pose.stretch);
        let height = SLIDER_HANDLE_HEIGHT / (1. + stretch * 0.6);
        let track_height = SLIDER_TRACK_HEIGHT / (1. + pose.stretch * 0.8);
        let thumb = super::motion::moving_thumb(fill, pose.rate)
            .absolute()
            .left(relative(position))
            .ml(ui_length(-(handle / 2.)))
            .top(ui_length((track_height - height) / 2.))
            .w(ui_length(handle))
            .h(ui_length(height))
            .when(focused, |thumb| {
                thumb.child(focus_outline(colors.focus_ring).g2_stroke(Curve::Pill, STROKE_FOCUS))
            });
        let (left, right) = if rtl { (track, fill) } else { (fill, track) };
        let indicator = div()
            .relative()
            .flex_none()
            .left(relative(pose.offset))
            .w(relative(1. + pose.stretch))
            .h(ui_length(track_height))
            .child(rail(position, steps, width, left, right))
            .child(thumb);

        // Keep GPUI's keyboard, focus and accessibility actions on the root. Its stock
        // SliderTrack writes on down and treats a cancelled drag as a successful release.
        Slider::new(&self.state)
            .disabled(disabled)
            .when(!disabled, |slider| slider.track_focus(&self.focus))
            .accessibility_label(self.label.clone())
            .w_full()
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .w_full()
                    .h(Self::height(window))
                    .child(
                        div()
                            .w_full()
                            .px(ui_length(SLIDER_HANDLE_WIDTH / 2.))
                            .child(indicator),
                    )
                    .when(!disabled, |track| {
                        track
                            .cursor_pointer()
                            .child(gesture::sensor(&self, shared, rtl, reduce, steps))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressed_handle_leaves_room_on_both_sides_without_moving_the_value() {
        assert_eq!(handle_width(-0.1), SLIDER_HANDLE_WIDTH);
        assert_eq!(handle_width(1.2), SLIDER_HANDLE_PRESSED_WIDTH);
        let width = SLIDER_TRACK_HEIGHT * 8.;
        for depth in [0., 0.5, 1.] {
            let clearance = SLIDER_HANDLE_GAP + handle_width(depth) / 2.;
            let [left, right] = segments(width, width / 2., clearance);
            assert_eq!(left, right);
            assert_eq!(left + right + clearance * 2., width);
            assert_eq!(segments(width, Pixels::ZERO, clearance)[0], Pixels::ZERO);
            assert_eq!(segments(width, width, clearance)[1], Pixels::ZERO);
            assert_eq!(
                segments(clearance, clearance / 2., clearance),
                [Pixels::ZERO; 2]
            );
        }
    }

    #[test]
    fn stop_count_follows_discrete_steps_only_when_they_fit() {
        let width = SLIDER_TRACK_HEIGHT * 8.;
        let intervals =
            |steps| stop_intervals(steps, width, SLIDER_TRACK_HEIGHT / 2., SLIDER_STOP_SIZE);
        assert_eq!(intervals(4.), 4);
        for steps in [0., -1., 3.5, 1000., f32::NAN, f32::INFINITY] {
            assert_eq!(intervals(steps), 1);
        }
    }
}
