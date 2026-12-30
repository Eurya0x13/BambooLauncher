// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from M3WavyProgress.kt and MochiWavyProgress.kt for BambooLauncher.
// GPUI paints only known transfer progress. Pausing snaps to the real value and stops the clock.

use std::{cell::Cell, f32::consts::TAU, time::Instant};

use gpui_kit::{
    Bounds, Hsla, IntoElement, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Styled as _,
    Window, canvas, point, px, size,
};

use super::super::{Curve, Spring, motion::Transition, smooth, tokens::*};

fn envelope(x: f32, length: f32, wavelength: f32) -> f32 {
    let taper = length.min(wavelength) * 0.5;
    if taper <= 0. {
        return 0.;
    }
    smooth(x.min(length - x) / taper)
}

fn wave_strength(length: f32, stroke: f32, wavelength: f32) -> f32 {
    let full = (stroke * 2.).max(wavelength * 0.75);
    smooth((length - stroke) / (full - stroke))
}

fn sampling_steps(length: f32, wavelength: f32) -> usize {
    ((length * 16. / wavelength).ceil() as usize).clamp(4, 256)
}

#[derive(Clone, Copy)]
struct Transfer {
    started: Instant,
    progress: Transition,
    strength: Spring,
}

impl Transfer {
    fn new(fraction: f32, now: Instant) -> Self {
        Self {
            started: now,
            progress: Transition::settled(fraction, now),
            strength: Spring::rest(0., now),
        }
    }

    fn advance(self, fraction: f32, running: bool, now: Instant) -> Self {
        if !running || fraction <= 0. || fraction >= 1. {
            return Self::new(fraction, now);
        }
        Self {
            started: self.started,
            progress: self.progress.advance(fraction, now, false),
            strength: self
                .strength
                .aim(f32::from(fraction < 0.995), now, MOTION_FAST),
        }
    }
}

pub(super) fn bar(fraction: f32, active: bool, rtl: bool, colors: Palette) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
                return None;
            }
            let now = Instant::now();
            let running = active && window.is_window_active() && !cx.reduce_motion();
            let state = window.use_keyed_state("transfer-wave", cx, |_, _| {
                Cell::new(Transfer::new(fraction, now))
            });
            let state = state.read(cx);
            let current = state.get().advance(fraction, running, now);
            state.set(current);
            let (shown, moving) = current.progress.sample(now, window);
            let period = MOTION_WAVE.as_secs_f64();
            let phase = TAU * (current.started.elapsed().as_secs_f64() / period).fract() as f32;
            let strength = current.strength.position(now).clamp(0., 1.);
            let stroke = f32::from(ui_length(WAVE_STROKE).to_pixels(window.rem_size()));
            let wave = f32::from(ui_length(WAVE_WAVELENGTH).to_pixels(window.rem_size()));
            let length = f32::from(bounds.size.width) * shown.min(fraction);
            let amplitude = wave_strength(length - stroke, stroke, wave) * strength;
            if !moving && (amplitude > 0.005 || current.strength.moving(now)) {
                window.request_animation_frame();
            }
            Some((length, stroke, wave, amplitude, phase))
        },
        move |bounds, frame, window, _| {
            let Some((length, stroke, wave, strength, phase)) = frame else {
                return;
            };
            let width = f32::from(bounds.size.width);
            let y = bounds.center().y;
            let at = |x| bounds.left() + px(if rtl { width - x } else { x });
            let gap = f32::from(ui_length(WAVE_GAP).to_pixels(window.rem_size()));
            let amplitude = f32::from(ui_length(WAVE_AMPLITUDE).to_pixels(window.rem_size()));
            let rest = if length > 0. { length + gap } else { 0. };
            let track = colors.accent.opacity(0.18);
            if rest < width {
                flat(window, at(rest), at(width), y, px(stroke), track);
            }
            if length <= 0. {
                return;
            }
            if strength <= 0.005 {
                flat(window, at(0.), at(length), y, px(stroke), colors.accent);
                return;
            }

            let span = length - stroke;
            let steps = sampling_steps(span, wave);
            let mut path = PathBuilder::stroke(px(stroke));
            if let PathStyle::Stroke(style) = &mut path.style {
                style.line_cap = LineCap::Round;
                style.line_join = LineJoin::Round;
            }
            path.move_to(point(at(stroke * 0.5), y));
            for i in 1..=steps {
                let x = span * (i as f32 / steps as f32);
                let height = amplitude * strength * envelope(x, span, wave);
                let offset = height * (TAU * x / wave - phase).sin();
                path.line_to(point(at(x + stroke * 0.5), y + px(offset)));
            }
            if let Ok(shape) = path.build() {
                window.paint_path(shape, colors.accent);
            }
        },
    )
    .size_full()
}

fn flat(window: &mut Window, a: Pixels, b: Pixels, y: Pixels, stroke: Pixels, color: Hsla) {
    let length = (a - b).abs();
    let origin = point(a.min(b), y - stroke / 2.);
    let bounds = Bounds::new(origin, size(length, stroke));
    Curve::Pill.paint(bounds, color, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_has_stationary_caps_and_bounded_work_at_every_width() {
        let wave = f32::from(WAVE_WAVELENGTH);
        let stroke = f32::from(WAVE_STROKE);
        for length in [0., stroke, wave, wave * 2., wave * 500.] {
            assert_eq!(envelope(0., length, wave), 0.);
            assert_eq!(envelope(length, length, wave), 0.);
            assert!((4..=256).contains(&sampling_steps(length, wave)));
        }
        assert_eq!(wave_strength(stroke, stroke, wave), 0.);
        assert_eq!(wave_strength(wave, stroke, wave), 1.);
        assert_eq!(envelope(wave / 2., wave, wave), 1.);
    }

    #[test]
    fn pausing_reducing_motion_or_finishing_stops_the_wave() {
        let start = Instant::now();
        let live = Transfer::new(0.3, start).advance(0.6, true, start);
        let now = start + MOTION_FAST;
        assert_eq!(live.strength.position(now), 1.);
        for (fraction, active) in [(0.6, false), (0., true), (1., true)] {
            let stopped = live.advance(fraction, active, now);
            assert_eq!(stopped.strength.position(now), 0.);
            assert!(!stopped.strength.moving(now));
        }
        let end = live.advance(0.999, true, now);
        assert_eq!(end.strength.position(now + MOTION_FAST), 0.);
    }
}
