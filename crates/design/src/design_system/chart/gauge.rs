// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! GPUI adaptation of MochiGauge.kt and the determinate arc in MochiProgressRing.kt.
mod dial;

use crate::design_system::{
    Curve, MotionPreset, MotionSpring, content::text::counter_text, palette, tokens::*,
};
use gpui_kit::{
    App, Bounds, Div, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, base::LayoutDirection, canvas, div,
    prelude::FluentBuilder as _, relative,
};
use std::{cell::Cell, ops::RangeInclusive, time::Instant};

const TRACK_ALPHA: f32 = 0.3;

#[derive(Clone, Copy)]
struct Reading {
    min: f64,
    max: f64,
    value: f64,
}

impl Reading {
    fn new(value: f64, range: RangeInclusive<f64>) -> Self {
        let (min, max) = range.into_inner();
        let (min, max) = if min.is_finite() && max.is_finite() && min < max {
            (min, max)
        } else {
            (0., 100.)
        };
        let value = if value.is_finite() {
            value
        } else if value == f64::INFINITY {
            max
        } else {
            min
        };
        Self { min, max, value }
    }

    // A sensor can report a finite value beyond the scale. Preserve the readout,
    // but stop the painted indicator and the accessibility range at the endpoint.
    fn bounded(self) -> f64 {
        self.value.clamp(self.min, self.max)
    }

    fn rounded(self) -> i64 {
        // Kotlin roundToLong breaks ties toward positive infinity.
        if self.value.fract() == -0.5 {
            self.value.ceil() as i64
        } else {
            self.value.round() as i64
        }
    }

    fn fraction(self) -> f32 {
        let value = self.bounded();
        let span = self.max - self.min;
        let fraction = if span.is_finite() {
            (value - self.min) / span
        } else {
            // Opposite finite endpoints can overflow when subtracted directly.
            (value * 0.5 - self.min * 0.5) / (self.max * 0.5 - self.min * 0.5)
        };
        fraction as f32
    }
}

fn animate(track: &mut MotionSpring, target: f32, now: Instant, snap: bool) -> f32 {
    // A stream of different readings can arrive on every paint. Consume the
    // previous interval before handing its position and velocity to the new goal.
    track.sample(now, snap);
    track.aim(target, now, MotionPreset::Page, snap);
    track.value().clamp(0., 1.)
}

struct Scale {
    id: ElementId,
    value: f64,
    range: RangeInclusive<f64>,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    min_label: Option<SharedString>,
    max_label: Option<SharedString>,
    color: Option<Hsla>,
    format: Option<Box<dyn Fn(f64) -> i64>>,
}

struct Frame {
    root: Stateful<Div>,
    color: Hsla,
    fraction: f32,
    number: i64,
    moving: bool,
    rtl: bool,
}

#[derive(Clone, Copy)]
enum Endpoints {
    Dial,
    Linear { rtl: bool },
}

impl Endpoints {
    fn row(self) -> Div {
        let row = div().flex();
        match self {
            Self::Dial => row,
            Self::Linear { rtl } => row
                .when(rtl, |row| row.flex_row_reverse())
                .flex_wrap()
                .gap_x(ui_length(SPACE_S2))
                .gap_y(ui_length(SPACE_S1)),
        }
    }

    fn slot(self, maximum: bool) -> Div {
        let slot = div().min_w_0();
        match self {
            Self::Dial => slot.truncate(),
            // Wrap at the natural label widths before wrapping an individual
            // caption. Auto margins keep a lone endpoint on its own edge.
            Self::Linear { rtl } => slot.flex_none().max_w_full().whitespace_normal().when_else(
                maximum != rtl,
                |slot| slot.ml_auto().text_right(),
                |slot| slot.mr_auto().text_left(),
            ),
        }
    }
}

impl Scale {
    fn new(id: impl Into<ElementId>, value: f64) -> Self {
        Self {
            id: id.into(),
            value,
            range: 0.0..=100.0,
            label: None,
            accessibility_label: None,
            min_label: None,
            max_label: None,
            color: None,
            format: None,
        }
    }

    fn frame(&self, window: &mut Window, cx: &mut App) -> Frame {
        let reading = Reading::new(self.value, self.range.clone());
        let target = reading.fraction();
        let state = window.with_element_namespace("gauge", |window| {
            window.use_keyed_state(self.id.clone(), cx, |_, _| {
                Cell::new(MotionSpring::rest(target))
            })
        });
        let state = state.read(cx);
        let mut track = state.get();
        let snap = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        let fraction = animate(&mut track, target, Instant::now(), snap);
        state.set(track);

        let number = match &self.format {
            Some(format) => format(reading.value),
            None => reading.rounded(),
        };
        let name = self.accessibility_label.as_ref().or(self.label.as_ref());
        let root = div()
            .id(self.id.clone())
            .role(Role::ProgressIndicator)
            .when_some(name.cloned(), |node, label| node.aria_label(label))
            .aria_min_numeric_value(reading.min)
            .aria_max_numeric_value(reading.max)
            .aria_numeric_value(reading.bounded())
            .flex()
            .flex_col();
        Frame {
            root,
            number,
            moving: track.running(),
            color: self.color.unwrap_or_else(|| palette(cx).accent),
            fraction,
            rtl: LayoutDirection::global(cx).is_rtl(),
        }
    }

    fn endpoints(&self, layout: Endpoints, ink: Hsla) -> Option<Div> {
        if self.min_label.is_none() && self.max_label.is_none() {
            return None;
        }
        let label = |text, maximum| TEXT_SETTINGS_FOOTNOTE.label(layout.slot(maximum), text);
        Some(
            layout
                .row()
                .text_color(ink)
                .children(self.min_label.clone().map(|text| label(text, false)))
                .when(matches!(layout, Endpoints::Dial), |row| {
                    row.child(div().flex_1())
                })
                .children(self.max_label.clone().map(|text| label(text, true))),
        )
    }
}

macro_rules! scale_options {
    () => {
        /// Non-finite, empty or reversed ranges fall back to the default 0–100 scale.
        pub fn range(mut self, range: RangeInclusive<f64>) -> Self {
            self.scale.range = range;
            self
        }

        pub fn label(mut self, label: impl Into<SharedString>) -> Self {
            self.scale.label = Some(label.into());
            self
        }

        /// Supply a spoken name when the surrounding UI already displays the label.
        pub fn accessibility_label(mut self, name: impl Into<SharedString>) -> Self {
            self.scale.accessibility_label = Some(name.into());
            self
        }

        pub fn min_label(mut self, text: impl Into<SharedString>) -> Self {
            self.scale.min_label = Some(text.into());
            self
        }

        pub fn max_label(mut self, text: impl Into<SharedString>) -> Self {
            self.scale.max_label = Some(text.into());
            self
        }

        pub fn color(mut self, color: Hsla) -> Self {
            self.scale.color = Some(color);
            self
        }

        pub fn format(mut self, format: impl Fn(f64) -> i64 + 'static) -> Self {
            self.scale.format = Some(Box::new(format));
            self
        }
    };
}

/// A 270-degree dial with eleven ticks and a rolling numeric readout.
#[derive(IntoElement)]
pub struct Gauge {
    scale: Scale,
    size: Pixels,
    stroke: Pixels,
}

impl Gauge {
    pub fn new(id: impl Into<ElementId>, value: f64) -> Self {
        Self {
            scale: Scale::new(id, value),
            size: METRIC_GAUGE_SIZE,
            stroke: METRIC_GAUGE_STROKE,
        }
    }

    scale_options!();

    pub fn size(mut self, size: Pixels) -> Self {
        if size > Pixels::ZERO && f32::from(size).is_finite() {
            self.size = size;
        }
        self
    }

    pub fn stroke_width(mut self, stroke: Pixels) -> Self {
        if stroke > Pixels::ZERO && f32::from(stroke).is_finite() {
            self.stroke = stroke;
        }
        self
    }
}

impl RenderOnce for Gauge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let frame = self.scale.frame(window, cx);
        let ink = palette(cx);
        let stroke = self.stroke;
        let color = frame.color;
        let fraction = frame.fraction;
        let dial = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if frame.moving {
                    crate::design_system::motion::repaint_visible(bounds, window);
                }
                dial::paint(bounds, stroke, fraction, color, ink.text_muted, window)
            },
        )
        .absolute()
        .inset_0();
        let value = div()
            .text_size(ui_length(self.size * 0.24))
            .line_height(ui_length(self.size * 0.29))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink.text)
            .child(counter_text("dial-number", frame.number));
        let endpoints = self.scale.endpoints(Endpoints::Dial, ink.text_muted);
        frame
            .root
            .relative()
            .flex_none()
            .size(ui_length(self.size))
            .items_center()
            .justify_center()
            .child(dial)
            .child(value)
            .children(self.scale.label.map(|label| {
                TEXT_SETTINGS_FOOTNOTE
                    .label(div().max_w(relative(0.62)).truncate(), label)
                    .text_color(ink.text_muted)
            }))
            .children(endpoints.map(|row| row.absolute().bottom_0().w(relative(0.62))))
    }
}

/// A capacity meter. Omit the label for a standalone bar with optional endpoint labels.
#[derive(IntoElement)]
pub struct LinearGauge {
    scale: Scale,
    suffix: SharedString,
    track: Option<Hsla>,
}

impl LinearGauge {
    pub fn new(id: impl Into<ElementId>, value: f64) -> Self {
        Self {
            scale: Scale::new(id, value),
            suffix: "".into(),
            track: None,
        }
    }

    scale_options!();

    pub fn value_suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.suffix = suffix.into();
        self
    }

    pub fn track_color(mut self, color: Hsla) -> Self {
        self.track = Some(color);
        self
    }
}

fn fill_bounds(mut bounds: Bounds<Pixels>, fraction: f32, rtl: bool) -> Option<Bounds<Pixels>> {
    let total = bounds.size.width;
    let height = bounds.size.height;
    if fraction <= 0. || total <= Pixels::ZERO || height <= Pixels::ZERO {
        return None;
    }
    bounds.size.width = (total * fraction).max(height).min(total);
    if rtl {
        bounds.origin.x += total - bounds.size.width;
    }
    Some(bounds)
}

impl RenderOnce for LinearGauge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let frame = self.scale.frame(window, cx);
        let ink = palette(cx);
        let color = frame.color;
        let track = self.track.unwrap_or(Hsla {
            a: TRACK_ALPHA,
            ..color
        });
        let rtl = frame.rtl;
        let fraction = frame.fraction;
        let bar = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if frame.moving {
                    crate::design_system::motion::repaint_visible(bounds, window);
                }
                Curve::Pill.paint(bounds, track, window);
                if let Some(fill) = fill_bounds(bounds, fraction, rtl) {
                    Curve::Pill.paint(fill, color, window);
                }
            },
        )
        .flex_none()
        .w_full()
        .h(ui_length(METRIC_GAUGE_TRACK_HEIGHT));
        let endpoints = self
            .scale
            .endpoints(Endpoints::Linear { rtl }, ink.text_muted);
        frame
            .root
            .w_full()
            .gap(ui_length(SPACE_TIGHT))
            .children(self.scale.label.map(|label| {
                div()
                    .flex()
                    .w_full()
                    .items_end()
                    .text_color(ink.text)
                    .gap(ui_length(SPACE_TIGHT))
                    .when(rtl, |row| row.flex_row_reverse())
                    .child(TEXT_ACTION.label(div().min_w_0().flex_1().truncate(), label))
                    .child(
                        TEXT_ACTION.apply(
                            div()
                                .flex()
                                .flex_none()
                                .text_color(ink.text_muted)
                                .child(counter_text("linear-number", frame.number))
                                .child(self.suffix),
                        ),
                    )
            }))
            .child(bar)
            .children(endpoints.map(|row| row.w_full()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};
    use std::time::Duration;

    #[test]
    fn ranges_clamp_invalid_values_and_handle_extreme_spans() {
        let reading = |value| Reading::new(value, -20.0..=80.0);
        assert_eq!(reading(f64::NAN).value, -20.);
        assert_eq!(reading(f64::NEG_INFINITY).fraction(), 0.);
        assert_eq!(reading(f64::INFINITY).fraction(), 1.);
        assert_eq!(reading(30.).fraction(), 0.5);
        assert_eq!(reading(-1.5).rounded(), -1);
        assert_eq!(reading(120.).rounded(), 120);
        assert_eq!(reading(120.).bounded(), 80.);
        assert_eq!(reading(120.).fraction(), 1.);
        assert_eq!(Reading::new(0., f64::MIN..=f64::MAX).fraction(), 0.5);
        for range in [
            10.0..=10.0,
            20.0..=10.0,
            f64::NAN..=42.,
            0.0..=f64::INFINITY,
        ] {
            assert_eq!(Reading::new(75., range).fraction(), 0.75);
        }
    }

    #[test]
    fn linear_captions_wrap_and_keep_their_own_edge_even_without_a_partner() {
        use gpui_kit::{FlexWrap, Length};

        assert_ne!(
            Endpoints::Dial.row().style().flex_wrap,
            Some(FlexWrap::Wrap)
        );
        for rtl in [false, true] {
            let layout = Endpoints::Linear { rtl };
            assert_eq!(layout.row().style().flex_wrap, Some(FlexWrap::Wrap));
            for maximum in [false, true] {
                let mut slot = layout.slot(maximum);
                let style = slot.style();
                assert_eq!(style.flex_shrink, Some(0.));
                assert_eq!(style.margin.left == Some(Length::Auto), maximum != rtl);
                assert_eq!(style.margin.right == Some(Length::Auto), maximum == rtl);
            }
        }
    }

    #[test]
    fn small_fills_are_capsules_and_stay_inside_narrow_tracks() {
        let track = |width| Bounds::new(point(px(7.), px(0.)), size(px(width), px(8.)));
        assert!(fill_bounds(track(100.), 0., false).is_none());
        assert!(fill_bounds(track(0.), 0.2, false).is_none());
        assert_eq!(fill_bounds(track(3.), 0.1, true), Some(track(3.)));
        let left = fill_bounds(track(100.), 0.01, false).unwrap();
        let right = fill_bounds(track(100.), 0.01, true).unwrap();
        assert_eq!(left.size.width, px(8.));
        assert_eq!(left.left(), px(7.));
        assert_eq!(right.right(), track(100.).right());
        assert_eq!(fill_bounds(track(100.), 1., false), Some(track(100.)));
    }

    #[test]
    fn continuous_targets_move_while_dragging_and_settle_after_release() {
        let start = Instant::now();
        let mut track = MotionSpring::rest(0.);
        let mut shown = 0.;
        for step in 1..=30 {
            let now = start + Duration::from_millis(step * 16);
            shown = animate(&mut track, step as f32 / 30., now, false);
        }
        assert!(shown > 0.5 && shown < 1.);
        let end = start + Duration::from_secs(2);
        assert_eq!(animate(&mut track, 1., end, false), 1.);
        assert!(!track.running());
    }

    #[test]
    fn interrupted_motion_preserves_velocity_and_reduced_motion_snaps() {
        let now = Instant::now();
        let mut track = MotionSpring::rest(0.);
        assert_eq!(animate(&mut track, 1., now, false), 0.);
        let turn = now + Duration::from_millis(90);
        let mid = animate(&mut track, 1., turn, false);
        assert!(mid > 0. && mid < 1.);
        let velocity = track.velocity();
        assert!(velocity > 0.);
        assert_eq!(animate(&mut track, 0., turn, false), mid);
        assert_eq!(track.velocity(), velocity);
        assert_eq!(
            animate(&mut track, 0., turn + Duration::from_secs(2), false),
            0.
        );
        assert!(!track.running());
        assert_eq!(animate(&mut track, 0.8, turn, true), 0.8);
        assert_eq!(track.velocity(), 0.);
        assert!(!track.running());
    }
}
