// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! TaskProgress from MochiTaskProgressCard.kt, with the launcher's determinate transfer wave.
//! The indeterminate bar follows MochiIndicators.kt and MochiWavyProgress.kt.
use super::*;
use bamboo_design::design_system::{LayoutDirection, content::crossfade, transfer_progress};
use gpui_kit::{ElementId, Pixels, Stateful, canvas};
use std::{cell::Cell, f32::consts::PI};

#[derive(Clone, Copy)]
struct Sweep {
    cycle: f32,
    last: Option<Instant>,
}

impl Sweep {
    const NEW: Self = Self {
        cycle: 0.35,
        last: None,
    };

    fn advance(&mut self, now: Instant, running: bool) {
        if !running {
            self.last = None;
            return;
        }

        if let Some(last) = self.last.replace(now) {
            let dt = now.saturating_duration_since(last).as_secs_f32().min(0.1);
            self.cycle = (self.cycle + dt / MOTION_INDETERMINATE_SWEEP.as_secs_f32()).fract();
        }
    }
}

fn segment(cycle: f32, rtl: bool) -> (f32, f32) {
    let u = cycle.rem_euclid(1.);
    let eased = u * u * (3. - 2. * u);
    let span = 0.32 + 0.22 * (PI * u).sin();
    let head = -0.02 + (1.04 + span) * eased;
    let start = (head - span).clamp(0., 1.);
    let end = head.clamp(0., 1.);
    if rtl {
        (1. - end, 1. - start)
    } else {
        (start, end)
    }
}

fn indeterminate(label: &'static str, active: bool, cx: &App) -> Div {
    let accent = palette(cx).accent;
    let rtl = LayoutDirection::global(cx).is_rtl();
    let bar = canvas(
        move |bounds, window, cx| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            let reduced = cx.reduce_motion() || window.is_a11y_active();
            let running = active
                && !reduced
                && window.is_window_active()
                && visible.size.width > Pixels::ZERO
                && visible.size.height > Pixels::ZERO;
            let state = window.use_keyed_state("task-sweep", cx, |_, _| Cell::new(Sweep::NEW));
            let state = state.read(cx);
            let mut sweep = state.get();
            sweep.advance(Instant::now(), running);
            state.set(sweep);
            if running {
                window.request_animation_frame();
            }
            segment(if reduced { 0.5 } else { sweep.cycle }, rtl)
        },
        move |bounds, (start, end), window, _| {
            let width = bounds.size.width;
            let height = bounds.size.height.min(width);
            if height <= Pixels::ZERO {
                return;
            }
            Curve::Pill.paint(bounds, accent.opacity(0.3), window);
            if end - start > 0.002 {
                let span = width - height;
                let mut fill = bounds;
                fill.origin.x += span * start;
                fill.size.width = span * (end - start) + height;
                Curve::Pill.paint(fill, accent, window);
            }
        },
    )
    .w_full()
    .h(ui_length(LINEAR_TRACK_HEIGHT));
    div().flex().size_full().items_center().child(
        div()
            .id("unknown-progress")
            .role(Role::ProgressIndicator)
            .aria_label(label)
            .w_full()
            .child(bar),
    )
}

#[derive(Clone, Copy)]
struct Snapshot {
    label: &'static str,
    reading: Option<Reading>,
    active: bool,
}

impl Snapshot {
    fn animating(&self, current: bool, active: bool) -> bool {
        // The determinate bar snaps flat when paused. Keep its wave and digits
        // alive only through the existing fade. A real pause stops both layers.
        active && self.active && (current || self.reading.is_some())
    }
}

/// A single task meter. Use None for an unknown total and inactive for a paused job.
pub fn task_progress(
    id: impl Into<ElementId>,
    label: &'static str,
    fraction: Option<f32>,
    active: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let reading = fraction.map(from_fraction);
    meter(id.into(), label, reading, active, window, cx)
}

fn from_fraction(value: f32) -> Reading {
    let fraction = if value.is_nan() {
        0.
    } else {
        value.clamp(0., 1.)
    };
    Reading {
        fraction,
        percent: (fraction * 100.) as u8,
    }
}

pub(super) fn download_progress(
    job: &Download,
    active: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let reading = Reading::from_progress(&job.progress);
    let label = if reading.is_none() {
        job.kind.stage_label(job.progress.stage)
    } else if job.progress.stage == Stage::PackArchive {
        tr!("整合包下载进度")
    } else if job.kind.is_java_extract() {
        tr!("解包进度")
    } else {
        tr!("文件进度")
    };
    meter(
        ("download-progress", job.id).into(),
        label,
        reading,
        active,
        window,
        cx,
    )
}

/// Keep the task controls outside the transition. Only change layers when a total
/// appears or disappears, so a retiring bar retains its exact last reading.
pub(super) fn meter(
    id: ElementId,
    label: &'static str,
    reading: Option<Reading>,
    active: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let fade = window.with_element_namespace(id.clone(), |window| {
        crossfade(
            "meter",
            reading.is_some(),
            Snapshot {
                label,
                reading,
                active,
            },
            window,
            cx,
        )
    });
    let meter = fade
        .render(|snapshot, current| {
            let running = snapshot.animating(current, active);
            let Some(Reading { fraction, percent }) = snapshot.reading else {
                return indeterminate(snapshot.label, running, cx);
            };
            let text = format!("{percent}%");
            let bar = transfer_progress("known-progress", snapshot.label, fraction, running, cx)
                .aria_value(text.clone())
                .aria_numeric_value(f64::from(percent));
            let digits = if running {
                div().child(InlineText::new("task-percent").counter_label(text))
            } else {
                div().child(text)
            };
            row()
                .size_full()
                .gap(ui_length(SPACE_S3))
                .child(div().flex_1().min_w_0().child(bar))
                .child(
                    TEXT_SETTINGS_FOOTNOTE
                        .apply(digits.flex_none().text_color(palette(cx).text_muted)),
                )
        })
        .w_full()
        .h(ui_length(TEXT_SETTINGS_FOOTNOTE.line_height));
    meter.id(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_retiring_wave_keeps_its_motion_only_while_the_job_is_active() {
        let wave = Snapshot {
            label: "download",
            reading: Some(from_fraction(0.49)),
            active: true,
        };
        assert!(wave.animating(true, true));
        assert!(wave.animating(false, true));
        assert!(!wave.animating(false, false));
        let paused = Snapshot {
            active: false,
            ..wave
        };
        assert!(!paused.animating(false, true));
        let sweep = Snapshot {
            reading: None,
            ..wave
        };
        assert!(sweep.animating(true, true));
        assert!(!sweep.animating(false, true));
        assert!(!sweep.animating(true, false));
    }

    #[test]
    fn numeric_readouts_never_round_up_to_completion() {
        assert_eq!(from_fraction(f32::NAN).percent, 0);
        assert_eq!(from_fraction(-0.5).percent, 0);
        assert_eq!(from_fraction(0.999).percent, 99);
        assert_eq!(from_fraction(1_f32.next_down()).percent, 99);
        assert_eq!(from_fraction(1.1).percent, 100);
    }

    #[test]
    fn indeterminate_interval_is_bounded_and_mirrored() {
        for n in 0..=100 {
            let phase = n as f32 / 100.;
            let (a, b) = segment(phase, false);
            assert!(a >= 0. && a <= b && b <= 1.);
            assert_eq!(segment(phase, true), (1. - b, 1. - a));
        }
        assert_eq!(segment(0., false), segment(1., false));
        let (a, b) = segment(0.5, false);
        assert!((a + b - 1.).abs() < 0.00001);
    }

    #[test]
    fn pausing_a_sweep_does_not_charge_idle_time_on_resume() {
        let mut sweep = Sweep::NEW;
        let start = Instant::now();
        sweep.advance(start, true);
        sweep.advance(start + Duration::from_millis(40), true);
        let at_pause = sweep.cycle;
        assert!(at_pause > Sweep::NEW.cycle);
        sweep.advance(start + Duration::from_millis(80), false);
        sweep.advance(start + Duration::from_secs(9), true);
        assert_eq!(sweep.cycle, at_pause);
    }
}
