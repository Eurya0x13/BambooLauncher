// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiTabRow uses the same fractional page for text, underline and scroll.
//! On desktop the strip also accepts a direct drag across the measured labels.
use crate::design_system::{AxisDrag, Spring, TabScroll, tokens::MOTION_SETTLE};
use bamboo_design::pointer::axis_drag;
use gpui_kit::base::TextSelection;
use gpui_kit::{
    App, Bounds, Div, HitboxBehavior, IntoElement, ParentElement as _, Pixels, Point, PointerEvent,
    PointerKind, ScrollEvent, ScrollSource, Styled as _, TouchPhase, Window, canvas, div, px,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Default)]
pub(super) struct Gesture {
    drag: Cell<Option<Contact>>,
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
    selected: usize,
    viewport: f32,
    extent: f32,
    origin: f32,
    offset: f32,
    active: bool,
    dx: f32,
    speed: f32,
    last: u64,
    position: f32,
}

impl Contact {
    fn matches_strip<const N: usize>(self, slots: &Slots<N>, selected: usize) -> bool {
        self.selected == selected
            && self.viewport == slots.viewport
            && (self.mode == Mode::Browse || self.extent == slots.extent)
    }

    fn sample(&mut self, dx: f32, time_ns: u64) {
        if self.dx != dx {
            // The first move includes all travel before axis takeover. Require
            // another touch sample before projecting a fling from that travel.
            if (!self.touch || self.dx != 0.) && time_ns > self.last {
                let seconds = (time_ns - self.last) as f32 * 1e-9;
                self.speed = (dx - self.dx) / seconds;
            }
            self.dx = dx;
            self.last = time_ns;
        }
    }

    fn target(self, scale: f32, time_ns: u64) -> Option<usize> {
        if !self.active || self.mode == Mode::Browse || self.dx.abs() < 5. * scale {
            return None;
        }
        let fling = self.mode == Mode::Page
            && self.dx.abs() > 12. * scale
            && time_ns.saturating_sub(self.last) < 80_000_000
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
    fn begin(
        &self,
        start: Point<Pixels>,
        touch: bool,
        row: Option<Bounds<Pixels>>,
        time_ns: u64,
    ) -> bool {
        let mut origin = self.position;
        let mode = if let Some(bounds) = row {
            // A long row pans independently. Its underline can still be
            // dragged directly without moving the labels under the pointer.
            let local = f32::from(start.x - bounds.left());
            if !(0.0..=self.slots.extent).contains(&local) {
                return false;
            }
            let w = self.slots.between(&self.slots.widths, self.position);
            let line = f32::from(bounds.bottom() - start.y) < 12. * self.scale
                && (local - self.slots.center(self.position)).abs() <= 0.32 * w + 1.5 * self.scale;
            if !line && self.slots.extent > self.slots.viewport + 0.5 {
                // Let the scrolling strip own touch input and native inertia.
                if touch {
                    return false;
                }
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
            last: time_ns,
            position: self.position,
        }));
        true
    }

    fn contact(&self, row: bool, touch: bool) -> Option<Contact> {
        self.gesture
            .drag
            .get()
            .filter(|c| c.touch == touch && (c.mode != Mode::Page) == row)
    }

    // The bound callback retains its down-frame pager. Refresh only the
    // changing geometry while this contact is still on the same strip.
    fn refresh_strip(&self) {
        let Some(mut drag) = self.gesture.drag.get() else {
            return;
        };
        if drag.mode == Mode::Label && !drag.active && drag.origin == drag.position {
            drag.origin = self.position;
            drag.position = self.position;
        } else if drag.mode == Mode::Browse && drag.extent != self.slots.extent {
            drag.offset = f32::from(self.scroll.handle().offset().x) - drag.dx;
            drag.extent = self.slots.extent;
        }
        self.gesture.drag.set(Some(drag));
    }

    fn pan(&self, x: f32) -> f32 {
        let extent = self
            .gesture
            .drag
            .get()
            .filter(|d| d.mode == Mode::Browse)
            .map_or(self.slots.extent, |drag| drag.extent);
        let handle = self.scroll.handle();
        let mut offset = handle.offset();
        offset.x = px(x.clamp((self.slots.viewport - extent).min(0.), 0.));
        handle.set_offset(offset);
        offset.x.into()
    }

    fn update(&self, mut drag: Contact, dx: f32, time_ns: u64) {
        let taking_over = !drag.active;
        if taking_over {
            self.scroll.stop();
            drag.active = true;
        }

        if drag.mode == Mode::Browse && taking_over {
            drag.offset = f32::from(self.scroll.handle().offset().x);
        }
        drag.sample(dx, time_ns);
        self.show(drag);
    }

    fn show(&self, mut drag: Contact) {
        if drag.mode == Mode::Browse {
            // Retire excess travel at either edge. Reversing the mouse should
            // move the strip immediately, even after dragging outside the row.
            let target = drag.offset + drag.dx;
            let shown = self.pan(target);
            if shown != target {
                drag.offset = shown - drag.dx;
            }
        } else {
            drag.position = self.slots.progress(&drag);
        }
        self.gesture.drag.set(Some(drag));
    }

    fn release_position(&self, mut drag: Contact, dx: f32) {
        // Lift may correct a predicted coordinate. It is not a new fling sample.
        if drag.active && drag.dx != dx {
            drag.dx = dx;
            self.show(drag);
        }
    }

    fn finish(&self, cancel: bool, time_ns: u64, window: &mut Window, cx: &mut App) -> bool {
        let Some(drag) = self.gesture.drag.take() else {
            return false;
        };
        if drag.mode == Mode::Label && drag.active {
            self.scroll.release_strip();
        }
        if !cancel
            && window.is_window_active()
            && let Some(index) = drag.target(self.scale, time_ns)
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
        div()
            .relative()
            .size_full()
            // Paint the sensor behind the content so nested controls arbitrate first.
            .child(self.clone().sensor(false))
            .child(
                div()
                    .relative()
                    .size_full()
                    .left(px(self.shift))
                    .child(page),
            )
    }

    fn pointer(
        &self,
        row: bool,
        bounds: Bounds<Pixels>,
        e: &PointerEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let touch = e.kind == PointerKind::Touch;
        if e.event.phase == TouchPhase::Started {
            if self.gesture.drag.get().is_some()
                || cx.has_active_drag()
                || window.captured_hitbox().is_some()
                || (!row
                    && N != 0
                    && !touch
                    && TextSelection::is_selectable_at(e.start_position, window, cx))
            {
                return false;
            }
            return self.begin(e.start_position, touch, row.then_some(bounds), e.time_ns);
        }
        let Some(drag) = self.contact(row, touch) else {
            return false;
        };
        if e.event.phase == TouchPhase::Cancelled
            || cx.has_active_drag()
            || window.captured_hitbox().is_some()
        {
            return self.finish(true, e.time_ns, window, cx);
        }

        let dx = f32::from(e.event.position.x - e.start_position.x);
        if e.event.phase == TouchPhase::Ended {
            self.release_position(drag, dx);
            return self.finish(false, e.time_ns, window, cx);
        }
        self.update(drag, dx, e.time_ns);
        true
    }

    fn sensor(self: Rc<Self>, row: bool) -> impl IntoElement {
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hit, window, _| {
                let view = window.current_view();
                if row {
                    self.refresh_strip();
                }
                let pager = self.clone();
                axis_drag(&hit, AxisDrag::Horizontal, window, move |e, window, cx| {
                    let handled = pager.pointer(row, bounds, e, window, cx);
                    if handled && e.event.phase != TouchPhase::Started {
                        cx.notify(view);
                    }
                    handled
                });

                // Preserve the vertical mouse-wheel fallback on overflowing rows.
                if row && self.slots.extent > self.slots.viewport {
                    window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                        if phase.capture() || e.source != ScrollSource::Pointer {
                            return;
                        }
                        let delta = e.delta.pixel_delta(window.line_height());
                        if delta.x == Pixels::ZERO && hit.should_handle_scroll(window) {
                            self.scroll.stop();
                            self.pan(f32::from(self.scroll.handle().offset().x + delta.y));
                            cx.notify(view);
                            cx.stop_propagation();
                        }
                    });
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests;
