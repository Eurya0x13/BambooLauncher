// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! GPUI adaptation of MochiChartData and MochiChartDefaults (mochi-compose 8cecc3d1).
//! Values stay in domain units until the final conversion to screen coordinates.

mod cartesian;
mod gauge;
mod sector;
mod selection;

pub use cartesian::{BarArrangement, BarChart, LineChart};
pub use gauge::{Gauge, LinearGauge};
pub use sector::SectorChart;

use super::palette;
use gpui_kit::{App, Hsla, SharedString};

#[derive(Clone, Debug, PartialEq)]
pub struct ChartPoint {
    pub label: SharedString,
    pub value: f64,
    pub color: Option<Hsla>,
}

impl ChartPoint {
    pub fn new(label: impl Into<SharedString>, value: f64) -> Self {
        Self {
            label: label.into(),
            value,
            color: None,
        }
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartSeries {
    pub label: SharedString,
    pub points: Vec<ChartPoint>,
    pub color: Option<Hsla>,
}

impl ChartSeries {
    pub fn new(label: impl Into<SharedString>, points: Vec<ChartPoint>) -> Self {
        Self {
            label: label.into(),
            points,
            color: None,
        }
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartBehavior {
    pub selectable: bool,
    pub keep_selection: bool,
    pub dim_alpha: f32,
    pub animate: bool,
    pub annotation_above_chart: bool,
}

impl Default for ChartBehavior {
    fn default() -> Self {
        Self {
            selectable: true,
            keep_selection: false,
            dim_alpha: 0.3,
            animate: true,
            annotation_above_chart: false,
        }
    }
}

/// Mochi's three series colors, then each mixed 45% toward the grouped surface.
/// Bamboo's neutral theme supplies the second and third inks from its status palette.
pub fn chart_color(index: usize, cx: &App) -> Hsla {
    let colors = palette(cx);
    let ink = [colors.accent, colors.info, colors.warning][index % 3];
    if index % 6 < 3 {
        ink
    } else {
        ink.blend(colors.surface.opacity(0.45))
    }
}

pub fn format_value(value: f64) -> String {
    if !value.is_finite() {
        return "–".into();
    }
    let precision = if value.abs() < 100. { 2 } else { 0 };
    let raw = format!("{:.*}", precision, value.abs());
    let (whole, tail) = raw.split_once('.').unwrap_or((&raw, ""));
    let tail = tail.trim_end_matches('0');
    let mut result = String::new();
    if value < 0. && (whole != "0" || !tail.is_empty()) {
        result.push('-');
    }
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    if !tail.is_empty() {
        result.push('.');
        result.push_str(tail);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_labels_follow_the_chart_precision_and_grouping() {
        assert_eq!(format_value(12000.2), "12,000");
        assert_eq!(format_value(-14.1), "-14.1");
        assert_eq!(format_value(-0.0001), "0");
        assert_eq!(format_value(2.3456), "2.35");
        assert_eq!(format_value(f64::NAN), "–");
    }
}
