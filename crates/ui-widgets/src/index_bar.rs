// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiIndexBar.kt (8cecc3d1). Sampling affects the labels, never the pointer map.
use crate::design_system::{MotionPreset, MotionSpring, palette, tokens::*};
use crate::staging::line_width;
use gpui_kit::{
    App, Bounds, ElementId, FontWeight, HitboxBehavior, Hsla, InteractiveElement as _, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, TextAlign, TouchDragEvent,
    TouchPhase, WeakFocusHandle, Window,
    base::{LayoutDirection, LogicalStyledExt as _},
    canvas, div, fill, point, px, size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

/// Place the rail at the logical end of a flexible child, leaving its bubble unclipped.
pub fn indexed_row(
    body: impl gpui_kit::IntoElement,
    index: Option<gpui_kit::Stateful<gpui_kit::Div>>,
    cx: &App,
) -> gpui_kit::Div {
    crate::row()
        .size_full()
        .gap_0()
        .flex_row_dir(cx)
        .child(body)
        .children(index)
}

#[derive(Clone, Copy)]
struct Geometry {
    count: usize,
    pad: f32,
    band: f32,
    segments: usize,
}

impl Geometry {
    fn new(height: f32, count: usize, line: f32, inset: f32) -> Self {
        let last = count.saturating_sub(1);
        let safe = ((count as f32 * line - height) / (2. * last.max(1) as f32)).ceil();
        let pad = inset.max(safe).min(((height - 1.) * 0.5).max(0.));
        let band = (height - 2. * pad).max(1.) / count.max(1) as f32;
        let stride = (line / band).ceil().max(1.) as usize;
        let segments = if last == 0 || height < 2. * line {
            0
        } else {
            (last / stride).max(1)
        };
        Self {
            count,
            pad,
            band,
            segments,
        }
    }

    fn index(self, y: f32) -> usize {
        (((y - self.pad) / self.band) as usize).min(self.count.saturating_sub(1))
    }

    fn center(self, i: usize) -> f32 {
        self.pad + (i as f32 + 0.5) * self.band
    }

    fn samples(self) -> impl Iterator<Item = usize> {
        (0..=self.segments)
            .map(move |n| {
                let last = self.count.saturating_sub(1);
                (n * last + self.segments / 2) / self.segments.max(1)
            })
            .take(self.count)
    }
}

#[derive(Clone, Copy)]
struct Contact {
    touch: bool,
    index: usize,
    y: f32,
}

struct State {
    contact: Cell<Option<Contact>>,
    last: Cell<Option<Contact>>,
    focus: RefCell<Option<WeakFocusHandle>>,
    bubble: Cell<MotionSpring>,
}

impl State {
    fn lost_focus(&self, window: &Window, cx: &App) -> bool {
        self.contact.get().is_some()
            && (!window.is_window_active()
                || *self.focus.borrow() != window.focused(cx).map(|focus| focus.downgrade()))
    }

    fn cancel(&self) {
        self.contact.set(None);
        self.focus.take();
    }

    fn sample(&self, now: Instant, reduce: bool) -> f32 {
        let active = self.contact.get().is_some();
        let mut bubble = self.bubble.get();
        let preset = if active {
            MotionPreset::Pop
        } else {
            MotionPreset::Settle
        };
        bubble.aim(f32::from(active), now, preset, reduce);
        let amount = bubble.sample(now, reduce).max(0.);
        self.bubble.set(bubble);
        if !active && !bubble.running() {
            self.last.set(None);
        }
        amount
    }
}

// The pivot is the inner edge facing the rail. Clamp the center once at the
// resting size; using the animated radius here would make either end drift.
fn bubble_bounds(
    rail: Bounds<Pixels>,
    y: f32,
    scale: f32,
    amount: f32,
    rtl: bool,
) -> Bounds<Pixels> {
    let diameter = (METRIC_INDEX_BUBBLE * scale).min(rail.size.height);
    let radius = diameter / 2.;
    let center = px(y).clamp(radius, rail.size.height - radius);
    let side = diameter * amount;
    let gap = SPACE_S3 * scale;
    let x = if rtl {
        rail.right() + gap
    } else {
        rail.left() - gap - side
    };
    Bounds::new(point(x, rail.top() + center - side / 2.), size(side, side))
}

/// The host's list owns focus. It can preview the held section without committing
/// expensive work until the release callback. Dropping the bar cancels its preview.
#[derive(Clone)]
pub struct IndexBar {
    labels: Rc<[SharedString]>,
    state: Rc<State>,
}

impl IndexBar {
    pub fn new(labels: impl IntoIterator<Item = SharedString>) -> Self {
        Self {
            labels: labels.into_iter().collect(),
            state: Rc::new(State {
                contact: Cell::new(None),
                last: Cell::new(None),
                focus: RefCell::new(None),
                bubble: Cell::new(MotionSpring::rest(0.)),
            }),
        }
    }

    pub fn preview(&self) -> Option<usize> {
        self.state.contact.get().map(|c| c.index)
    }

    pub fn cancel(&self) {
        self.state.cancel();
    }

    /// Logical width. Longer labels such as years need more room than single letters.
    pub fn width(&self, window: &Window) -> f32 {
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let widest = self
            .labels
            .iter()
            .map(|text| line_width(text, TEXT_MICRO.size, &style, window))
            .fold(0., f32::max);
        (widest.ceil() + logical::SPACE_S2).max(f32::from(METRIC_INDEX_BAR))
    }

    pub fn view(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        current: usize,
        on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
        window: &Window,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        if !window.is_window_active() {
            self.cancel();
        }
        let bar = self.clone();
        let index = self.preview().unwrap_or(current);
        let value = self.labels.get(index).cloned().unwrap_or_default();
        div()
            .id(id)
            .role(Role::Label)
            .aria_label(label)
            .aria_value(value)
            .cursor_pointer()
            .w(ui_length(px(self.width(window))))
            .h_full()
            .flex_none()
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hit, window, cx| {
                        let empty = bar.labels.is_empty() || bounds.size.height <= Pixels::ZERO;
                        if bar.preview().is_some() && (empty || bar.state.lost_focus(window, cx)) {
                            bar.cancel();
                            window.request_animation_frame();
                        }
                        if empty {
                            bar.state.sample(Instant::now(), true);
                            return;
                        }
                        let scale = f32::from(window.rem_size()) / 16.;
                        let geometry = Geometry::new(
                            bounds.size.height.into(),
                            bar.labels.len(),
                            f32::from(TEXT_MICRO.line_height) * scale,
                            logical::SPACE_S1 * scale,
                        );
                        bar.paint(bounds, geometry, current, scale, window, cx);
                        let view = window.current_view();
                        let state = bar.state;
                        let dispatch = Rc::new(
                            move |phase: TouchPhase,
                                  touch: bool,
                                  y: Pixels,
                                  window: &mut Window,
                                  cx: &mut App| {
                                let contact = state.contact.get();
                                if phase == TouchPhase::Started {
                                    if contact.is_some()
                                        || !window.is_window_active()
                                        || cx.has_active_drag()
                                    {
                                        return;
                                    }
                                    state
                                        .focus
                                        .replace(window.focused(cx).map(|f| f.downgrade()));
                                } else if !contact.is_some_and(|p| p.touch == touch) {
                                    return;
                                } else if state.lost_focus(window, cx)
                                    || window.default_prevented()
                                    || cx.has_active_drag()
                                {
                                    state.cancel();
                                    cx.notify(view);
                                    return;
                                }
                                match phase {
                                    TouchPhase::Started | TouchPhase::Moved => {
                                        let y = f32::from(y - bounds.top());
                                        let index = geometry.index(y);
                                        let point = Contact { touch, index, y };
                                        state.contact.set(Some(point));
                                        state.last.set(Some(point));
                                    }
                                    TouchPhase::Ended => {
                                        // Commit the preview, never a fresh row from a stray up.
                                        state.cancel();
                                        if let Some(point) = contact {
                                            on_select(&point.index, window, cx);
                                        }
                                    }
                                    TouchPhase::Cancelled => state.cancel(),
                                }
                                cx.notify(view);
                                window.prevent_default();
                                cx.stop_propagation();
                            },
                        );
                        let down = dispatch.clone();
                        let area = hit.clone();
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                            if phase.bubble()
                                && e.button == MouseButton::Left
                                && !window.last_input_was_touch()
                                && area.is_hovered(window)
                                && !window.default_prevented()
                            {
                                down(TouchPhase::Started, false, e.position.y, window, cx);
                            }
                        });
                        let drag = dispatch.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                let step = if e.pressed_button == Some(MouseButton::Left) {
                                    TouchPhase::Moved
                                } else {
                                    TouchPhase::Cancelled
                                };
                                drag(step, false, e.position.y, window, cx);
                            }
                        });
                        let up = dispatch.clone();
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                            if phase.capture() && e.button == MouseButton::Left {
                                up(TouchPhase::Ended, false, e.position.y, window, cx);
                            }
                        });
                        let exit = dispatch.clone();
                        window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                            if phase.capture() && e.pressed_button != Some(MouseButton::Left) {
                                exit(TouchPhase::Cancelled, false, bounds.top(), window, cx);
                            }
                        });
                        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                            if phase.bubble()
                                && (e.phase != TouchPhase::Started
                                    || (hit.is_hovered(window) && !window.default_prevented()))
                            {
                                dispatch(e.phase, true, e.position.y, window, cx);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }

    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        geo: Geometry,
        current: usize,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let colors = palette(cx);
        let active = self.preview();
        let selected = active.unwrap_or(current);
        let line = TEXT_MICRO.line_height * scale;
        for i in geo.samples() {
            let y = if geo.segments == 0 {
                bounds.center().y
            } else {
                bounds.top() + px(geo.center(i))
            };
            let ink = if selected == i {
                colors.accent_ink
            } else {
                colors.text_muted
            };
            let row = Bounds::new(
                point(bounds.left(), y - line / 2.),
                size(bounds.size.width, line),
            );
            label(
                &self.labels[i],
                row,
                TEXT_MICRO.size * scale,
                FontWeight::SEMIBOLD,
                ink,
                window,
                cx,
            );
        }

        let Some(last) = self.state.last.get() else {
            return;
        };
        let reduce = cx.reduce_motion() || window.is_a11y_active() || !window.is_window_active();
        let amount = self.state.sample(Instant::now(), reduce);
        if self.state.bubble.get().running() {
            window.request_animation_frame();
        }
        if amount <= 0.001 {
            return;
        }

        let alpha = amount.min(1.);
        let rtl = LayoutDirection::global(cx).is_rtl();
        let bubble = bubble_bounds(bounds, last.y, scale, amount, rtl);
        let side = bubble.size.width;
        if side < px(1.) {
            return;
        }
        let shadow = popover_shadow(colors.shadow.opacity(alpha));
        window.paint_drop_shadows(bubble, (side / 2.).into(), &[shadow]);
        window.paint_quad(
            fill(bubble, colors.floating_surface().opacity(alpha)).corner_radii(side / 2.),
        );
        label(
            &self.labels[last.index],
            bubble,
            TEXT_DISPLAY.size * scale * amount,
            FontWeight::BOLD,
            colors.accent_ink.opacity(alpha),
            window,
            cx,
        );
    }
}

fn label(
    text: &SharedString,
    bounds: Bounds<Pixels>,
    font: Pixels,
    weight: FontWeight,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let mut style = window.text_style();
    style.font_weight = weight;
    style.color = color;
    let limit = bounds.size.width * 0.8;
    let measured = line_width(text, font, &style, window);
    let size = font * (f32::from(limit) / measured.max(1.)).min(1.);
    let runs = [style.to_run(text.len())];
    let line = window
        .text_system()
        .shape_line(text.clone(), size.max(px(1.)), &runs, None);
    let origin = point(bounds.center().x - line.width / 2., bounds.top());
    let _ = line.paint(
        origin,
        bounds.size.height,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampled_years_keep_both_ends_and_all_hit_bands() {
        for height in [64., 97., 215., 396.] {
            let geo = Geometry::new(height, 18, 14., 4.);
            let samples = geo.samples().collect::<Vec<_>>();
            assert_eq!(samples.first(), Some(&0));
            assert_eq!(samples.last(), Some(&17));
            for pair in samples.windows(2) {
                assert!(geo.center(pair[1]) - geo.center(pair[0]) >= 13.99);
            }
            for i in 0..18 {
                assert_eq!(geo.index(geo.center(i)), i);
            }
            assert_eq!(geo.index(-20.), 0);
            assert_eq!(geo.index(height + 20.), 17);
        }
    }

    #[test]
    fn empty_and_short_index_bars_do_not_duplicate_labels() {
        assert_eq!(Geometry::new(10., 0, 14., 4.).samples().count(), 0);
        assert_eq!(Geometry::new(10., 2, 14., 4.).samples().count(), 1);
        assert_eq!(Geometry::new(28., 1, 14., 4.).samples().count(), 1);
    }

    #[test]
    fn bubble_scales_from_the_rail_without_vertical_drift() {
        for height in [28., 188.] {
            let rail = Bounds::new(point(px(112.), px(92.)), size(px(20.), px(height)));
            for y in [-14., height * 0.5, height + 32.] {
                for rtl in [true, false] {
                    let full = bubble_bounds(rail, y, 1., 1., rtl);
                    assert!(full.top() >= rail.top());
                    assert!(full.bottom() <= rail.bottom());
                    for amount in [0.125, 0.5, 1.02] {
                        let frame = bubble_bounds(rail, y, 1., amount, rtl);
                        assert!((frame.center().y - full.center().y).abs() < px(0.001));
                        let edge = |b: Bounds<Pixels>| if rtl { b.left() } else { b.right() };
                        assert!((edge(frame) - edge(full)).abs() < px(0.001));
                        assert_eq!(frame.size.width, full.size.width * amount);
                    }
                }
            }
        }
    }

    #[test]
    fn cancelling_keeps_the_last_label_until_settled_but_drops_the_preview() {
        let start = Instant::now();
        let at = |ms| start + std::time::Duration::from_millis(ms);
        let bar = IndexBar::new(["A".into(), "B".into()]);
        let state = &bar.state;
        let contact = Some(Contact {
            touch: true,
            index: 1,
            y: 55.,
        });
        state.contact.set(contact);
        state.last.set(contact);
        assert_eq!(state.sample(start, false), 0.);
        let partial = state.sample(at(72), false);
        let speed = state.bubble.get().velocity();
        assert!(partial > 0. && partial < 1. && speed > 0.);
        bar.cancel();
        assert_eq!(bar.preview(), None);
        assert_eq!(state.sample(at(96), false), partial);
        assert_eq!(state.bubble.get().velocity(), speed);
        assert_eq!(state.last.get().unwrap().index, 1);
        let closing = state.sample(at(180), false);
        assert!(state.bubble.get().velocity() < 0.);
        state.contact.set(contact);
        assert_eq!(state.sample(at(196), false), closing);
        assert!(state.sample(at(476), false) > 1.);
        bar.cancel();
        state.sample(at(510), false);
        assert_eq!(state.sample(at(1600), false), 0.);
        assert!(state.last.get().is_none());
        assert!(!state.bubble.get().running());
    }

    #[test]
    fn reduced_motion_finishes_a_live_pop_and_cancellation_without_extra_frames() {
        let bar = IndexBar::new(["A".into()]);
        let state = &bar.state;
        let start = Instant::now();
        state.contact.set(Some(Contact {
            touch: false,
            index: 0,
            y: 24.,
        }));
        state.last.set(state.contact.get());
        state.sample(start, false);
        assert!(state.bubble.get().running());
        assert_eq!(state.sample(start, true), 1.);
        assert!(!state.bubble.get().running());
        bar.cancel();
        assert_eq!(state.sample(start, true), 0.);
        assert!(state.last.get().is_none());
        assert!(!state.bubble.get().running());
    }
}
