// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiTabRow uses the same fractional page for text, underline and scroll.
//! On desktop the strip also accepts a direct drag across the measured labels.
use crate::design_system::{Spring, TabScroll, tokens::MOTION_SETTLE};
use gpui_kit::base::TextSelection;
use gpui_kit::{
    App, Bounds, Div, HitboxBehavior, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels,
    Point, ScrollEvent, ScrollSource, Styled as _, TouchPhase, Window, canvas, div, px,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Default)]
pub(super) struct Gesture {
    drag: Cell<Option<Contact>>,
    consumed: Cell<Option<bool>>,
    slide: Cell<Option<(usize, Spring)>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Browse,
    Label,
    Page,
}

#[derive(Clone, Copy)]
struct Contact {
    mode: Mode,
    touch: bool,
    start: Point<Pixels>,
    selected: usize,
    viewport: f32,
    extent: f32,
    origin: f32,
    offset: f32,
    active: bool,
    dx: f32,
    speed: f32,
    last: Instant,
    position: f32,
}

impl Contact {
    fn matches_strip<const N: usize>(self, slots: &Slots<N>, selected: usize) -> bool {
        self.selected == selected
            && self.viewport == slots.viewport
            && (self.mode == Mode::Browse || self.extent == slots.extent)
    }

    fn sample(&mut self, dx: f32, now: Instant) {
        if self.dx != dx {
            let elapsed = now.duration_since(self.last).as_secs_f32();
            // A touchscreen first reports the whole movement beyond slop.
            // There is no time sample for the original down in that event.
            if !self.touch || self.dx != 0. {
                self.speed = (dx - self.dx) / elapsed.max(1. / 240.);
            }
            self.dx = dx;
            self.last = now;
        }
    }

    fn target(self, scale: f32, now: Instant) -> Option<usize> {
        if !self.active || self.mode == Mode::Browse || self.dx.abs() < 5. * scale {
            return None;
        }
        let fling = self.mode == Mode::Page
            && self.dx.abs() > 12. * scale
            && now.duration_since(self.last).as_millis() < 80
            && self.speed.abs() > 400. * scale;
        let target = if !fling {
            self.position.round()
        } else if self.speed < 0. {
            self.position.ceil()
        } else {
            self.position.floor()
        } as usize;
        (target != self.selected).then_some(target)
    }

    fn shift(self, scale: f32, count: usize) -> f32 {
        // Keep drawing only the live panel. The first pixels follow the
        // pointer directly, then resist before the blank edge grows too far.
        let at_edge = self.position == self.origin
            && (self.origin == 0. || self.origin == count.saturating_sub(1) as f32);
        let limit = if at_edge { 24. } else { 96. } * scale;
        let limit = limit.min(self.viewport * 0.25).max(1.);
        self.offset + self.dx / (1. + self.dx.abs() / limit)
    }
}

pub(super) struct Slots<const N: usize> {
    centers: [f32; N],
    widths: [f32; N],
    pub extent: f32,
    pub viewport: f32,
    pages: usize,
}

impl<const N: usize> Slots<N> {
    #[cfg(test)]
    pub fn new(widths: [f32; N], viewport: f32) -> Self {
        Self::spaced(widths, viewport, 0.)
    }

    pub fn spaced(widths: [f32; N], viewport: f32, gap: f32) -> Self {
        let mut edge = 0.;
        let centers = widths.map(|w| {
            let center = edge + w * 0.5;
            edge += w + gap;
            center
        });
        Self {
            centers,
            pages: N,
            widths,
            extent: (edge - gap).max(0.),
            viewport: viewport.max(1.),
        }
    }

    fn between(&self, values: &[f32; N], page: f32) -> f32 {
        let i = page as usize;
        let start = values[i];
        let end = values[(i + 1).min(N - 1)];
        start + (end - start) * (page - i as f32)
    }

    pub fn center(&self, page: f32) -> f32 {
        self.between(&self.centers, page)
    }

    fn page(&self, x: f32) -> f32 {
        for (index, edge) in self.centers.windows(2).enumerate() {
            if x < edge[1] {
                return index as f32 + ((x - edge[0]) / (edge[1] - edge[0])).max(0.);
            }
        }
        N.saturating_sub(1) as f32
    }

    fn progress(&self, contact: &Contact) -> f32 {
        if contact.mode == Mode::Label {
            self.page(self.center(contact.origin) + contact.dx)
        } else {
            let fraction = (-contact.dx / self.viewport.max(1.)).clamp(-1., 1.);
            (contact.origin + fraction).clamp(0., self.pages.saturating_sub(1) as f32)
        }
    }
}

// A page control has a dynamic page count and no strip of measured text labels.
impl Slots<0> {
    fn pages(count: usize, viewport: f32) -> Self {
        Self {
            pages: count,
            extent: count as f32,
            ..Self::spaced([], viewport, 0.)
        }
    }
}

#[derive(Default)]
pub(crate) struct PageSwipe {
    gesture: Rc<Gesture>,
    scroll: Rc<TabScroll>,
}

impl PageSwipe {
    pub(crate) fn frame(
        &self,
        [selected, count]: [usize; 2],
        width: f32,
        position: f32,
        window: &Window,
        cx: &App,
        select: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> (impl FnOnce(Div) -> Div, Option<f32>) {
        let scale = f32::from(window.rem_size()) / 16.;
        let slots = Slots::pages(count, width);
        let (preview, _) = self.gesture.preview(&slots, selected, window);
        // Adjacent pages move as one strip. Only pulling past an end has resistance.
        let end = count.saturating_sub(1) as f32;
        let at_end = self.gesture.drag.get().is_some_and(|drag| {
            drag.origin == drag.position && (drag.origin == 0. || drag.origin == end)
        });
        let shift = if at_end || preview.is_none() {
            let (shift, moving) = self.gesture.slide(
                selected,
                count,
                scale,
                Instant::now(),
                cx.reduce_motion() || !window.is_window_active(),
            );
            if moving {
                window.request_animation_frame();
            }
            shift
        } else {
            self.gesture.slide.set(None);
            0.
        };
        let pager = Rc::new(Pager {
            gesture: self.gesture.clone(),
            scroll: self.scroll.clone(),
            slots,
            scale,
            selected,
            position: preview.unwrap_or(position),
            shift,
            select: Rc::new(select),
        });
        (move |body| pager.body(body), preview)
    }
}

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub(super) struct Pager<const N: usize> {
    pub gesture: Rc<Gesture>,
    pub scroll: Rc<TabScroll>,
    pub slots: Slots<N>,
    pub scale: f32,
    pub selected: usize,
    pub position: f32,
    pub shift: f32,
    pub select: Select,
}

impl Gesture {
    pub fn clear(&self) {
        self.drag.set(None);
    }

    /// An interrupted return starts from the visible panel offset. On a
    /// committed change PageScaffold owns the incoming page transition.
    pub fn slide(
        &self,
        selected: usize,
        count: usize,
        scale: f32,
        now: Instant,
        reduce: bool,
    ) -> (f32, bool) {
        let spring =
            if let Some(drag) = self.drag.get().filter(|d| d.active && d.mode == Mode::Page) {
                Spring::rest(drag.shift(scale, count), now)
            } else if !reduce
                && let Some((_, current)) = self.slide.get().filter(|(i, _)| *i == selected)
            {
                current.aim(0., now, MOTION_SETTLE)
            } else {
                self.slide.set(None);
                return (0., false);
            };
        self.slide.set(Some((selected, spring)));
        (spring.position(now), spring.moving(now))
    }

    pub fn preview<const N: usize>(
        &self,
        slots: &Slots<N>,
        selected: usize,
        window: &Window,
    ) -> (Option<f32>, bool) {
        let Some(drag) = self.drag.get() else {
            return (None, false);
        };
        if !window.is_window_active() || !drag.matches_strip(slots, selected) {
            self.clear();
            return (None, false);
        }
        let page = (drag.active && drag.mode != Mode::Browse).then_some(drag.position);
        (page, drag.active && drag.mode != Mode::Page)
    }
}

impl<const N: usize> Pager<N> {
    fn begin(&self, start: Point<Pixels>, touch: bool, row: Option<Bounds<Pixels>>) {
        let mut origin = self.position;
        let mode = if let Some(bounds) = row {
            // A long row pans independently. Its underline can still be
            // dragged directly without moving the labels under the pointer.
            let local = f32::from(start.x - bounds.left());
            if !(0.0..=self.slots.extent).contains(&local) {
                return;
            }
            let w = self.slots.between(&self.slots.widths, self.position);
            let line = f32::from(bounds.bottom() - start.y) < 12. * self.scale
                && (local - self.slots.center(self.position)).abs() <= 0.32 * w + 1.5 * self.scale;
            if !line && self.slots.extent > self.slots.viewport + 0.5 {
                Mode::Browse
            } else {
                let pressed = self.slots.page(local);
                if (self.position - pressed).abs() > 0.5 {
                    origin = pressed;
                }
                Mode::Label
            }
        } else {
            Mode::Page
        };
        self.gesture.drag.set(Some(Contact {
            mode,
            touch,
            start,
            selected: self.selected,
            viewport: self.slots.viewport,
            extent: self.slots.extent,
            origin,
            offset: if mode == Mode::Page {
                self.shift
            } else {
                self.scroll.handle().offset().x.into()
            },
            active: false,
            dx: 0.,
            speed: 0.,
            last: Instant::now(),
            position: self.position,
        }));
    }

    fn contact(&self, row: bool, touch: bool) -> Option<Contact> {
        self.gesture
            .drag
            .get()
            .filter(|c| c.touch == touch && (c.mode != Mode::Page) == row)
    }

    fn pan(&self, x: f32) {
        let handle = self.scroll.handle();
        let mut offset = handle.offset();
        offset.x = px(x.clamp((self.slots.viewport - self.slots.extent).min(0.), 0.));
        handle.set_offset(offset);
    }

    fn update(&self, mut drag: Contact, dx: f32, dy: f32) -> bool {
        let taking_over = !drag.active;
        if taking_over {
            let slop = if drag.touch { 0.01 } else { 5. * self.scale };
            if dx.abs().max(dy.abs()) < slop {
                return false;
            }
            if dy.abs() >= dx.abs() {
                self.gesture.clear();
                return false;
            }
            // The line can keep sliding while a press is below slop. Only a
            // grab anchored to the line follows it, not one on a distant label.
            if drag.mode == Mode::Label && drag.origin == drag.position {
                drag.origin = self.position;
            }
            self.scroll.stop();
            drag.active = true;
        }

        if drag.mode == Mode::Browse && (taking_over || drag.extent != self.slots.extent) {
            // Pick up the live offset at takeover. A count refresh can also
            // clamp an ongoing pan, so retain only the new pointer delta.
            drag.offset = f32::from(self.scroll.handle().offset().x) - drag.dx;
            drag.extent = self.slots.extent;
        }
        drag.sample(dx, Instant::now());
        if drag.mode == Mode::Browse {
            self.pan(drag.offset + dx);
        } else {
            drag.position = self.slots.progress(&drag);
        }
        self.gesture.drag.set(Some(drag));
        true
    }

    fn update_touch(&self, mut drag: Contact, delta: Point<Pixels>, phase: TouchPhase) -> bool {
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            // GPUI corrects predicted position on lift. Keep the corrected page
            // without treating that correction as a new flick after a pause.
            if drag.active && phase == TouchPhase::Ended {
                drag.dx += f32::from(delta.x);
                drag.position = self.slots.progress(&drag);
                self.gesture.drag.set(Some(drag));
            }
            return drag.active;
        }

        self.update(drag, drag.dx + f32::from(delta.x), delta.y.into())
    }

    fn finish(&self, cancel: bool, window: &mut Window, cx: &mut App) -> bool {
        let Some(drag) = self.gesture.drag.take() else {
            return false;
        };
        if drag.mode == Mode::Label && drag.active {
            self.scroll.release_strip();
        }
        if !cancel
            && window.is_window_active()
            && let Some(index) = drag.target(self.scale, Instant::now())
            && index < self.slots.pages
        {
            (self.select)(index, window, cx);
        }
        drag.active
    }

    pub fn strip(self: &Rc<Self>, row: Div) -> Div {
        row.child(self.clone().sensor(true))
    }

    pub fn body(self: &Rc<Self>, page: impl IntoElement) -> Div {
        let down = self.clone();
        div()
            .relative()
            .size_full()
            // Bubble behind the content. Focusable controls, text selection
            // and other drag handlers get the first chance to own a press.
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                if N != 0
                    && !window.default_prevented()
                    && !window.last_input_was_touch()
                    && window.captured_hitbox().is_none()
                    && !cx.has_active_drag()
                    // Window selection is registered above the page and claims drags
                    // after mouse-down. Check the original text hit before arming a swipe.
                    && !TextSelection::is_selectable_at(e.position, window, cx)
                {
                    down.begin(e.position, false, None);
                }
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .left(px(self.shift))
                    .child(page),
            )
            .child(self.clone().sensor(false))
    }

    fn sensor(self: Rc<Self>, row: bool) -> impl IntoElement {
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hit, window, _| {
                let view = window.current_view();
                // Focusable grid cards consume the bubbling down to preserve focus.
                // Observe it in capture, without taking the click away from the card.
                if row || N == 0 {
                    let down = self.clone();
                    let area = hit.clone();
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                        if (if row { phase.bubble() } else { phase.capture() })
                            && window.captured_hitbox().is_none()
                            && !cx.has_active_drag()
                            && e.button == MouseButton::Left
                            && !window.last_input_was_touch()
                            && area.is_hovered(window)
                        {
                            down.begin(e.position, false, row.then_some(bounds));
                        }
                    });
                }
                let moving = self.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    let Some(drag) = moving.contact(row, false) else {
                        return;
                    };
                    if phase.capture() {
                        if e.pressed_button != Some(MouseButton::Left)
                            || window.captured_hitbox().is_some()
                            || cx.has_active_drag()
                        {
                            moving.finish(true, window, cx);
                            cx.notify(view);
                        }
                        return;
                    }
                    let delta = e.position - drag.start;
                    if moving.update(drag, delta.x.into(), delta.y.into()) {
                        cx.notify(view);
                        cx.stop_propagation();
                    }
                });
                let up = self.clone();
                let mut claimed = false;
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if e.button != MouseButton::Left {
                        return;
                    }
                    if phase.capture() {
                        claimed = false;
                        if let Some(drag) = up.contact(row, false) {
                            let cancel = cx.has_active_drag() || window.captured_hitbox().is_some();
                            if !cancel {
                                let delta = e.position - drag.start;
                                up.update(drag, delta.x.into(), delta.y.into());
                            }
                            claimed = up.finish(cancel, window, cx);
                            if claimed {
                                cx.notify(view);
                            }
                        }
                    } else if claimed {
                        // Native buttons retired their pending downs in capture.
                        // Suppress only the click that would end a horizontal drag.
                        cx.stop_propagation();
                    }
                });
                let exit = self.clone();
                window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                    if phase.capture()
                        && e.pressed_button != Some(MouseButton::Left)
                        && exit.contact(row, false).is_some()
                    {
                        exit.finish(true, window, cx);
                        cx.notify(view);
                    }
                });

                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase.capture() {
                        return;
                    }
                    let delta = e.delta.pixel_delta(window.line_height());
                    if e.source == ScrollSource::Pointer {
                        // The pager locks touch to the horizontal axis. Preserve
                        // GPUI's vertical mouse wheel fallback on overflowing rows.
                        if row
                            && self.slots.extent > self.slots.viewport
                            && delta.x == Pixels::ZERO
                            && hit.should_handle_scroll(window)
                        {
                            self.scroll.stop();
                            self.pan(f32::from(self.scroll.handle().offset().x + delta.y));
                            cx.notify(view);
                            cx.stop_propagation();
                        }
                        return;
                    }
                    if e.touch_phase == TouchPhase::Started {
                        if !hit.should_handle_scroll(window) {
                            return;
                        }
                        self.gesture.consumed.set(None);
                        if delta.y.abs() > delta.x.abs() {
                            return;
                        }
                        self.begin(e.position, true, row.then_some(bounds));
                    }
                    let Some(drag) = self.contact(row, true) else {
                        // GPUI can synthesize horizontal momentum after Ended.
                        // It must not flip another page or scroll a vertical child.
                        if self.gesture.consumed.get() == Some(row)
                            && hit.should_handle_scroll(window)
                            && delta.x.abs() > delta.y.abs()
                        {
                            cx.stop_propagation();
                        }
                        return;
                    };
                    if drag.mode == Mode::Browse {
                        // Keep the platform's horizontal scrolling and inertia.
                        self.gesture.clear();
                        return;
                    }
                    let active = self.update_touch(drag, delta, e.touch_phase);
                    if matches!(e.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                        self.finish(e.touch_phase == TouchPhase::Cancelled, window, cx);
                    }
                    if active {
                        self.gesture.consumed.set(Some(row));
                        cx.notify(view);
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests;
