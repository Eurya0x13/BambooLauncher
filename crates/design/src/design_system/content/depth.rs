// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiBlurTransition.kt: Depth, BlurSlot and slotBlurAlpha. Depth has zero blur.
use super::super::{
    motion::response::Spring,
    scaled_panel, smooth,
    tokens::{MOTION_DEPTH_DELAY, MOTION_DEPTH_ENTER, MOTION_DEPTH_EXIT},
};
use gpui_kit::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, div,
    relative,
};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

#[derive(Clone)]
struct Layer<K, T> {
    key: K,
    slot: usize,
    snapshot: T,
    progress: Spring,
    start: Instant,
    hidden_scale: f32,
    leaving: bool,
}

impl<K, T> Layer<K, T> {
    fn alpha(&self) -> f32 {
        smooth(self.progress.frame.position / 0.86)
    }

    fn zoom(&self) -> f32 {
        self.hidden_scale + (1. - self.hidden_scale) * self.progress.frame.position
    }

    fn step(&mut self, now: Instant) {
        if now < self.start {
            return;
        }
        let response = if self.leaving {
            MOTION_DEPTH_EXIT
        } else {
            MOTION_DEPTH_ENTER
        };
        let target = f32::from(!self.leaving);
        // The first frame after the delay may already be late on a busy window.
        if !self.progress.running() {
            self.progress
                .advance(self.start, target, response.as_secs_f32(), 1., 0.001);
        }
        self.progress
            .advance(now, target, response.as_secs_f32(), 1., 0.001);
    }
}

fn update<K: Eq, T>(
    layers: &mut Vec<Layer<K, T>>,
    key: K,
    snapshot: T,
    now: Instant,
    reduced: bool,
    delay: Duration,
) -> bool {
    if reduced {
        layers.clear();
    }
    let initial = layers.is_empty();
    for layer in layers.iter_mut() {
        if layer.key != key && !layer.leaving {
            if !layer.progress.running() && layer.progress.frame.position == 1. {
                layer.hidden_scale = 0.95;
            }
            layer.leaving = true;
            layer.start = now;
        }
    }
    if let Some(layer) = layers.iter_mut().find(|layer| layer.key == key) {
        layer.snapshot = snapshot;
        if layer.leaving {
            // An interrupted exit already has visible ink. Don't delay it again.
            layer.start = now;
            layer.leaving = false;
        }
    } else {
        // Keep the GPUI namespace while a layer retires or reverses. Re-keying it
        // when it stops being selected would restart thumbnails and scroll state.
        let mut slot = 0;
        while layers.iter().any(|l| l.slot == slot) {
            slot += 1;
        }
        layers.push(Layer {
            key,
            slot,
            snapshot,
            progress: Spring::rest(f32::from(initial)),
            start: if initial { now } else { now + delay },
            hidden_scale: 1.04,
            leaving: false,
        });
    }

    for layer in layers.iter_mut() {
        layer.step(now);
    }
    layers.retain(|l| !l.leaving || l.progress.running());
    layers.iter().any(|l| now < l.start || l.progress.running())
}

/// A bounded content slot. Keep only lightweight display data for retiring keys.
/// Render the selected view last, above a pointer shield, with its real scroll state.
pub struct Depth<K, T>(&'static str, Vec<Layer<K, T>>, bool);

fn transition<K: Clone + Eq + 'static, T: Clone + 'static>(
    id: &'static str,
    key: K,
    snapshot: T,
    delay: Duration,
    window: &mut Window,
    cx: &mut App,
) -> Depth<K, T> {
    let state = window.use_keyed_state(id, cx, |_, _| RefCell::<Vec<Layer<K, T>>>::default());
    let mut layers = state.read(cx).borrow_mut();
    let reduced = cx.reduce_motion() || window.is_a11y_active() || !window.is_window_active();
    let moving = update(&mut layers, key, snapshot, Instant::now(), reduced, delay);
    if moving {
        window.request_animation_frame();
    }
    Depth(id, layers.clone(), moving)
}

pub fn depth<K: Clone + Eq + 'static, T: Clone + 'static>(
    id: &'static str,
    key: K,
    snapshot: T,
    window: &mut Window,
    cx: &mut App,
) -> Depth<K, T> {
    transition(id, key, snapshot, MOTION_DEPTH_DELAY, window, cx)
}

/// Non-interactive artwork inside a control. Preserve its size, origin and the
/// enclosing control's hitbox, including while a previous image is still visible.
pub struct Crossfade<K, T>(Depth<K, T>);

pub fn crossfade<K: Clone + Eq + 'static, T: Clone + 'static>(
    id: &'static str,
    key: K,
    snapshot: T,
    window: &mut Window,
    cx: &mut App,
) -> Crossfade<K, T> {
    Crossfade(transition(id, key, snapshot, Duration::ZERO, window, cx))
}

impl<K, T> Crossfade<K, T> {
    pub fn render<E: IntoElement>(self, mut render: impl FnMut(&T, bool) -> E) -> Div {
        let Depth(id, layers, _) = self.0;
        let order = layers
            .iter()
            .filter(|l| l.leaving)
            .chain(layers.iter().filter(|l| !l.leaving));
        div()
            .relative()
            .flex_none()
            .children(order.filter_map(|layer| {
                let alpha = layer.alpha();
                (alpha > 0.001).then(|| {
                    div()
                        .id((id, layer.slot))
                        .absolute()
                        .inset_0()
                        .opacity(alpha)
                        .child(render(&layer.snapshot, !layer.leaving))
                })
            }))
    }
}

impl<K, T> Depth<K, T> {
    pub fn render<E: IntoElement>(self, mut render: impl FnMut(&T, bool) -> E) -> Div {
        let Self(id, layers, moving) = self;
        let mut frame = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full();
        if moving {
            frame = frame.overflow_hidden();
        }
        for layer in layers.iter().filter(|l| l.leaving) {
            if layer.alpha() > 0.001 {
                let outgoing = render(&layer.snapshot, false);
                frame = frame.child(
                    div()
                        .id((id, layer.slot))
                        .absolute()
                        .inset_0()
                        .child(plane(layer, outgoing)),
                );
            }
        }
        if layers.len() > 1 {
            frame = frame.child(div().absolute().inset_0().occlude());
        }
        let active = layers.iter().find(|l| !l.leaving).unwrap();
        frame.child(
            div()
                .id((id, active.slot))
                .absolute()
                .inset_0()
                .child(plane(active, render(&active.snapshot, true))),
        )
    }
}

fn plane<K, T>(layer: &Layer<K, T>, content: impl IntoElement) -> Div {
    let zoom = layer.zoom();
    let origin = relative((1. - zoom) * 0.5);
    div()
        .absolute()
        .left(origin)
        .top(origin)
        .w(relative(zoom))
        .h(relative(zoom))
        .flex()
        .flex_col()
        .opacity(layer.alpha())
        .child(scaled_panel(content, zoom))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn update<K: Eq, T>(
        layers: &mut Vec<Layer<K, T>>,
        key: K,
        snapshot: T,
        now: Instant,
        reduced: bool,
    ) -> bool {
        super::update(layers, key, snapshot, now, reduced, MOTION_DEPTH_DELAY)
    }

    #[test]
    fn icon_crossfade_has_no_entry_delay_and_reverses_without_restarting() {
        let now = Instant::now();
        let mut v = vec![];
        let paint =
            |v: &mut Vec<_>, key, time| super::update(v, key, (), time, false, Duration::ZERO);
        assert!(!paint(&mut v, "a", now));
        assert!(paint(&mut v, "b", now));
        let mid = now + Duration::from_millis(35);
        paint(&mut v, "b", mid);
        assert!(v.iter().all(|s| s.alpha() > 0. && s.alpha() < 1.));
        let pose = v[0].progress.frame;
        paint(&mut v, "a", mid);
        assert_eq!(v[0].progress.frame, pose);
        assert!(!paint(&mut v, "a", now + Duration::from_secs(1)));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].alpha(), 1.);
    }

    #[test]
    fn first_paint_is_still_and_only_a_new_layer_waits() {
        let now = Instant::now();
        let mut v = vec![];
        assert!(!update(&mut v, 1, "a", now, false));
        assert_eq!(v[0].alpha(), 1.);
        assert!(update(&mut v, 2, "b", now, false));
        let mid = now + MOTION_DEPTH_DELAY;
        update(&mut v, 2, "b2", mid, false);
        assert_eq!(v[1].alpha(), 0.);
        assert_eq!(v[1].zoom(), 1.04);
        assert!(v[0].zoom() < 1.);
        let pose = v[0].progress.frame;
        update(&mut v, 1, "a2", mid, false);
        assert_eq!(v[0].progress.frame, pose);
        assert_eq!(v[0].start, mid);
        assert_eq!(v[0].slot, 0);
        assert_eq!(v.len(), 1);
        assert!(!update(
            &mut v,
            1,
            "a3",
            mid + Duration::from_secs(1),
            false
        ));
        assert_eq!(v[0].zoom(), 1.);
        assert_eq!(v[0].snapshot, "a3");
    }

    #[test]
    fn third_target_does_not_restart_the_first_exit() {
        let start = Instant::now();
        let mut layers = vec![];
        update(&mut layers, 0, (), start, false);
        update(&mut layers, 1, (), start, false);
        let time = start + Duration::from_millis(105);
        update(&mut layers, 1, (), time, false);
        update(&mut layers, 2, (), time, false);
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[0].start, start);
        assert!(!update(&mut layers, 2, (), time, true));
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].alpha(), 1.);
    }
}
