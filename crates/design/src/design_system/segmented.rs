//! A group of exclusive choices with one sliding marker.
mod lift;
mod rail;
mod scrub;

use std::{cell::Cell, rc::Rc, time::Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, ClickEvent, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, base::LayoutDirection, canvas, div, fill,
    point, px, size,
};

use super::tokens::*;
use super::{
    Button, ControlSize, Curve, IconName, control_glyph, navigation::follow::Ink, palette,
};

/// The space between the group and the marker of a plain segmented control.
const MARKER_INSET: Pixels = METRIC_SEGMENTED_INSET;

/// The padding of a picker. On touch the focus ring of a cell fills it exactly.
fn picker_inset() -> Pixels {
    Curve::focus_outset()
}

/// Picker controls share a full-size button face and one inset on either side.
pub struct PickerBar;

impl PickerBar {
    pub fn height() -> Pixels {
        BUTTON_MEDIUM + picker_inset() * 2.
    }

    /// Keep the space between painted faces inside the button's hit target.
    pub fn item(button: Button) -> Button {
        button.full_width().focus_inside(Curve::Control)
    }

    /// Measured text can change the slot widths, never the gesture recognizer.
    pub fn categories<const N: usize>(
        id: &'static str,
        labels: [SharedString; N],
        widths: [f32; N],
        selected: usize,
        cx: &App,
        select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Div {
        if N == 0 {
            return div();
        }
        div().w_full().child(Segments {
            id,
            items: labels.map(|label| (None, label)).into(),
            widths: Some(widths.into()),
            selected: selected.min(N.saturating_sub(1)),
            rtl: LayoutDirection::global(cx).is_rtl(),
            select: Rc::new(select),
        })
    }

    pub fn segmented(
        id: &'static str,
        label: &'static str,
        items: &[(Option<IconName>, &'static str)],
        selected: usize,
        on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Stateful<Div> {
        segmented(id, label, items, selected, on_select, cx)
    }
}

pub fn segmented(
    id: &'static str,
    label: &'static str,
    items: &[(Option<IconName>, &'static str)],
    selected: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let mut minimum = CONTROL_MIN_TARGET;
    if items.iter().any(|(glyph, _)| glyph.is_some()) {
        minimum += ICON_INLINE + SPACE_S2;
    }
    let count = items.len();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .relative()
        .min_w(ui_length(minimum * count as f32 + SPACE_MICRO * 2.))
        .when(count > 0, |group| {
            group.child(Segments {
                id,
                items: items
                    .iter()
                    .map(|&(glyph, text)| (glyph, text.into()))
                    .collect(),
                widths: None,
                selected: selected.min(count - 1),
                rtl: LayoutDirection::global(cx).is_rtl(),
                select: Rc::new(on_select),
            })
        })
}

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiSegmentedControl.kt: lay out equal cells and fade between two weights
// using the head position, independent of the selection committed on release.
#[derive(IntoElement)]
struct Segments {
    id: &'static str,
    items: Box<[(Option<IconName>, SharedString)]>,
    widths: Option<Rc<[f32]>>,
    selected: usize,
    rtl: bool,
    select: scrub::Select,
}

// With source-over compositing, two half-opaque glyphs lose a quarter of their
// shared stroke. Compensate the overlap without changing either endpoint.
fn stroke_alpha(weight: f32) -> f32 {
    weight + 0.5 * weight * (1. - weight)
}

fn segment_label(text: SharedString, weight: f32) -> Div {
    let label = |bold| {
        TEXT_SETTINGS_FOOTNOTE
            .label(div().min_w_0().truncate(), text.clone())
            .font_weight(if bold {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
    };
    if weight <= 0. || weight >= 1. {
        return label(weight >= 1.);
    }
    div()
        .relative()
        .min_w_0()
        .child(label(true).opacity(stroke_alpha(weight)))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(label(false).opacity(stroke_alpha(1. - weight))),
        )
}

fn key_target(key: &str, focused: usize, count: usize, rtl: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match key {
        "home" => 0,
        "end" => last,
        "left" | "right" if (key == "right") != rtl => (focused + 1).min(last),
        "left" | "right" => focused.saturating_sub(1),
        _ => return None,
    })
}

impl RenderOnce for Segments {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            items,
            widths,
            selected,
            rtl,
            select,
        } = self;
        let count = items.len();
        let colors = palette(cx);
        let scrub = scrub::Scrub {
            count,
            widths: widths.clone(),
            rtl,
            select: select.clone(),
        };
        let (pose, pointer, track, sensor) = rail::render(id, selected, scrub, window, cx);
        let keyboard = window.last_input_was_keyboard();
        let padding = SPACE_S3 + SPACE_MICRO;
        let focus = (0..count)
            .map(|index| {
                window
                    .use_keyed_state((id, index), cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone()
            })
            .collect::<Vec<_>>();
        let view = window.current_view();
        let input = pointer.clone();
        let change = select.clone();

        div()
            .relative()
            .when_else(
                widths.is_some(),
                |group| group.flex().w_full().items_center(),
                |group| group.grid().grid_cols(count.min(u16::MAX as usize) as u16),
            )
            .px(ui_length(SPACE_MICRO))
            .child(track)
            .children((0..count).map(|slot| {
                let index = if rtl { count - 1 - slot } else { slot };
                let (glyph, text) = items[index].clone();
                let width = widths.as_ref().map(|w| w[index]);
                let active = index == selected;
                let on_select = select.clone();
                let pointer = pointer.clone();
                let weight = pose.weight(index);
                let shift = pose.shift();
                // Keep feedback on the original cell through release. Switching
                // selection must not reset a half-finished press to full opacity.
                let down = super::selection_amount(
                    (id, index).into(),
                    !active && pose.pressed == Some(index),
                    window,
                    cx,
                );

                Button::animated(
                    (id, index),
                    text.clone(),
                    MOTION_FAST.as_millis() as u64,
                    move |motion| {
                        let pressed = if keyboard && !active {
                            motion.depth.clamp(0., 1.)
                        } else {
                            down
                        };
                        div()
                            .relative()
                            .left(ui_length(px(shift[0])))
                            .top(ui_length(px(shift[1])))
                            .flex()
                            .when_else(
                                width.is_some(),
                                |el| el.w(ui_length(px(width.unwrap_or_default()))).flex_none(),
                                |el| el.flex_grow(1.).px(ui_length(padding)),
                            )
                            .min_w_0()
                            .items_center()
                            .justify_center()
                            .gap(ui_length(SPACE_S2))
                            .h(ui_length(SPACE_S9))
                            .when(cfg!(target_os = "android"), |face| {
                                face.min_h(CONTROL_TOUCH_MIN_TARGET)
                                    .min_w(CONTROL_TOUCH_MIN_TARGET)
                            })
                            .text_color(colors.text)
                            .opacity(1. - 0.45 * pressed)
                            .children(glyph.map(|glyph| control_glyph(glyph, ICON_INLINE)))
                            .child(segment_label(text, weight))
                    },
                )
                .size(ControlSize::Small)
                .track_focus(&focus[index])
                .focus_inside(Curve::Pill)
                .selected_in_content(active)
                .on_click(move |event, window, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        if pointer.interrupt() {
                            cx.notify(view);
                        }
                    } else if pointer.consumed.get() {
                        return;
                    }
                    if !active {
                        #[cfg(target_os = "android")]
                        if crate::android::launcher(cx) {
                            pointer.ticks.tick(cx);
                        }
                        on_select(&index, window, cx);
                    }
                })
            }))
            .child(sensor)
            .on_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.modified() || window.default_prevented() {
                    return;
                }
                if key.key == "escape" {
                    if !input.interrupt() {
                        return;
                    }
                } else {
                    let Some(i) = focus.iter().position(|f| f.is_focused(window)) else {
                        return;
                    };
                    let Some(next) = key_target(&key.key, i, count, rtl) else {
                        return;
                    };
                    input.interrupt();
                    focus[next].focus(window, cx);
                    if next != selected {
                        #[cfg(target_os = "android")]
                        if crate::android::launcher(cx) {
                            input.ticks.tick(cx);
                        }
                        change(&next, window, cx);
                    }
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify(view);
            })
    }
}

// Copyright 2026 mochi-compose contributors (Apache-2.0).
// MochiSegmentedControl.kt: join the head to a point 55% of the way to the
// independently simulated tail. Compress the short axis as the capsule lengthens.
#[derive(Clone, Copy)]
struct Travel {
    selection: usize,
    ink: Ink,
    held: bool,
}

impl Travel {
    fn advance(
        previous: Option<Self>,
        selection: usize,
        mut target: [f32; 2],
        now: Instant,
        reduce_motion: bool,
        underline: bool,
        offset: Option<f32>,
    ) -> Self {
        let held = offset.is_some();
        let reflow = !held
            && previous
                .is_some_and(|p| !p.held && p.selection == selection && p.ink.goal() != target);
        target[0] += offset.unwrap_or(0.);
        let ink = Ink::change(
            previous.map(|p| p.ink),
            target,
            now,
            reduce_motion || reflow,
            underline,
        );
        Self {
            selection,
            ink: ink.held(held),
            held,
        }
    }

    fn capsule(self, track: Bounds<Pixels>, tab: Bounds<Pixels>, lift: f32) -> Bounds<Pixels> {
        let [x, width] = self.ink.sample();
        let lag = self.ink.lag() * 0.55;
        let t = (lag.abs() / (1.2 * width.max(1.))).min(1.);
        let thin = 1. - 0.16 * t * t * (3. - 2. * t);
        let grow = 0.14 * lift;
        let pad = (width + lag.abs()) * grow * 0.5;
        let left = (track.left() + px(x + lag.min(0.) - pad)).max(track.left());
        let right = (track.left() + px(x + width + lag.max(0.) + pad)).min(track.right());
        let height = (tab.size.height * thin * (1. + 0.6 * grow)).min(track.size.height);
        let top = tab.center().y - height * 0.5;
        Bounds::new(
            point(left, top),
            size((right - left).max(Pixels::ZERO), height),
        )
    }
}

#[derive(Clone, Copy)]
struct Face {
    bounds: Bounds<Pixels>,
    color: Hsla,
}

/// The marker is painted behind the buttons, using the active button's actual
/// prepaint bounds. Labels and update counts can change size in any language.
#[derive(IntoElement, Clone)]
pub struct Indicator {
    id: &'static str,
    selection: usize,
    underline: bool,
    color: Hsla,
    curve: Curve,
    measured: Rc<Cell<Option<Face>>>,
}

impl Indicator {
    pub fn new(id: &'static str, selection: usize, underline: bool, color: Hsla) -> Self {
        Self {
            id,
            selection,
            underline,
            color,
            curve: Curve::control_inset(MARKER_INSET),
            measured: Rc::default(),
        }
    }

    /// Match the resting outline of the selected button, including page chips.
    pub fn curve(mut self, curve: Curve) -> Self {
        self.curve = curve;
        self
    }

    pub fn target(self) -> impl IntoElement {
        canvas(
            move |bounds, _, _| {
                self.measured.set(Some(Face {
                    bounds,
                    color: self.color,
                }))
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

impl RenderOnce for Indicator {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let position = window.with_element_namespace(self.id, |window| {
            window.use_keyed_state("indicator", cx, |_, _| Cell::<Option<Travel>>::default())
        });

        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let Some(Face { bounds: tab, color }) = self.measured.get() else {
                    return;
                };
                let now = Instant::now();
                let state = position.read(cx);
                let target = [
                    f32::from(tab.left() - bounds.left()),
                    f32::from(tab.size.width),
                ];
                let travel = Travel::advance(
                    state.get(),
                    self.selection,
                    target,
                    now,
                    cx.reduce_motion(),
                    self.underline,
                    None,
                );
                state.set(Some(travel));
                if travel.ink.moving() {
                    window.request_animation_frame();
                }

                if self.underline {
                    let [left, width] = travel.ink.sample().map(px);
                    let height =
                        ui_length(METRIC_TAB_INDICATOR_HEIGHT).to_pixels(window.rem_size());
                    let at = point(bounds.left() + left + width * 0.18, tab.bottom() - height);
                    let rect = Bounds::new(at, size(width * 0.64, height));
                    window.paint_quad(fill(rect, color));
                } else {
                    let rect = travel.capsule(bounds, tab, 0.);
                    self.curve.paint(rect, color, window);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_change_keeps_shared_strokes_visible() {
        assert_eq!(stroke_alpha(0.), 0.);
        assert_eq!(stroke_alpha(1.), 1.);
        for step in 0..=100 {
            let w = step as f32 / 100.;
            let coverage = 1. - (1. - stroke_alpha(w)) * (1. - stroke_alpha(1. - w));
            assert!((0.85..=1.).contains(&coverage));
        }
    }

    #[test]
    fn keyboard_follows_the_displayed_order_and_leaves_activation_to_buttons() {
        for rtl in [false, true] {
            assert_eq!(key_target("home", 2, 4, rtl), Some(0));
            assert_eq!(key_target("end", 1, 4, rtl), Some(3));
            assert_eq!(key_target("enter", 1, 4, rtl), None);
            assert_eq!(key_target("space", 1, 4, rtl), None);
            let (back, next) = if rtl {
                ("right", "left")
            } else {
                ("left", "right")
            };
            assert_eq!(key_target(back, 1, 4, rtl), Some(0));
            assert_eq!(key_target(next, 1, 4, rtl), Some(2));
            assert_eq!(key_target(next, 3, 4, rtl), Some(3));
        }
    }

    #[test]
    fn release_hands_the_current_pose_to_the_selected_slot() {
        let now = Instant::now();
        let origin = [3., 74.];
        let rest = Travel::advance(None, 0, origin, now, false, false, None);
        let pick = Travel::advance(Some(rest), 0, origin, now, false, false, Some(58.));
        let at = now + std::time::Duration::from_millis(45);
        let held = Travel::advance(Some(pick), 0, origin, at, false, false, Some(58.));
        assert!(held.ink.sample()[0] > origin[0]);
        let goal = [83., 74.];
        let release = Travel::advance(Some(held), 1, goal, at, false, false, None);
        assert_eq!(release.ink.sample(), held.ink.sample());
        assert_eq!(release.ink.lag(), held.ink.lag());
        let cancel = Travel::advance(Some(held), 0, origin, at, false, false, None);
        assert_eq!(cancel.ink.sample(), held.ink.sample());
        let snap = Travel::advance(Some(held), 1, goal, at, true, false, None);
        assert_eq!(snap.ink.sample(), goal);
        assert!(!snap.ink.moving());
    }

    #[test]
    fn moving_indicator_follows_the_slot_immediately_on_resize_or_reduced_motion() {
        let start = Instant::now();
        let first = [3., 74.];
        let second = [83., 74.];
        let initial = Travel::advance(None, 0, first, start, false, false, None);
        let slide = Travel::advance(Some(initial), 1, second, start, false, false, None);
        let mid = start + MOTION_NORMAL / 4;
        let moving = Travel::advance(Some(slide), 1, second, mid, false, false, None);
        let left = moving.ink.sample()[0];
        assert!(first[0] < left && left < second[0]);
        let back = Travel::advance(Some(slide), 0, first, mid, false, false, None);
        assert_eq!(back.ink.sample(), moving.ink.sample());
        assert_eq!(back.ink.lag(), moving.ink.lag());
        let resized = [103., 94.];
        let reflow = Travel::advance(Some(slide), 1, resized, mid, false, false, None);
        assert_eq!(reflow.ink.sample(), resized);
        assert_eq!(reflow.ink.lag(), 0.);
        let reduced = Travel::advance(Some(slide), 0, first, mid, true, false, None);
        assert_eq!(reduced.ink.sample(), first);
        assert!(!reduced.ink.moving());
        assert_eq!(reduced.ink.lag(), 0.);
    }

    #[test]
    fn capsule_stretches_in_both_directions_and_settles_inside_the_track() {
        let track = Bounds::new(point(px(20.), px(40.)), size(px(160.), px(38.)));
        let start = Instant::now();
        for (from, to) in [(3., 83.), (83., 3.)] {
            let tab = Bounds::new(point(px(20. + to), px(43.)), size(px(74.), px(32.)));
            let goal = [to, 74.];
            let old = Travel::advance(None, 0, [from, 74.], start, false, false, None);
            let slide = Travel::advance(Some(old), 1, goal, start, false, false, None);
            let mid = start + MOTION_NORMAL / 4;
            let frame = Travel::advance(Some(slide), 1, goal, mid, false, false, None);
            let gel = frame.capsule(track, tab, 0.);
            assert!(gel.size.width > tab.size.width);
            assert!(gel.size.height < tab.size.height);
            assert!((f32::from(gel.center().y - tab.center().y)).abs() < 0.001);

            let mut rest = frame;
            for i in 1..=100 {
                let at = mid + std::time::Duration::from_millis(16 * i);
                rest = Travel::advance(Some(rest), 1, goal, at, false, false, None);
            }
            assert_eq!(rest.capsule(track, tab, 0.), tab);
            let held = rest.capsule(track, tab, 1.);
            assert!(held.size.height > tab.size.height);
            assert!(held.left() >= track.left() && held.right() <= track.right());
        }
    }
}
