// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from ChartCartesian.kt, MochiBarChart.kt, MochiLineChart.kt and ChartSelection.kt.
use super::*;
use gpui_kit::{
    ContentMask, LineCap, LineJoin, PathBuilder, PathStyle, Point, ShapedLine, TextAlign, fill,
    linear_color_stop, linear_gradient, point, size,
};

struct Ink<'a> {
    chart: &'a Cartesian,
    data: &'a Frame,
    origin: Point<Pixels>,
    unit: f32,
    selected: Option<usize>,
    strength: f32,
    colors: Vec<Hsla>,
}

impl Ink<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(self.at(x, y), size(px(width), px(height)))
    }

    fn scaled(&self, size: Pixels) -> f32 {
        f32::from(size) * self.unit
    }

    fn color(&self, s: usize, i: usize) -> Hsla {
        self.data.point_colors[s]
            .get(i)
            .copied()
            .flatten()
            .unwrap_or(self.colors[s])
    }

    fn alpha(&self, i: usize) -> f32 {
        if self.selected.is_some_and(|index| index != i) {
            mix(
                1.,
                self.chart.behavior.dim_alpha.clamp(0., 1.),
                self.strength,
            )
        } else {
            1.
        }
    }

    fn axis(&self, bounds: Bounds<Pixels>, rtl: bool, window: &mut Window, cx: &mut App) -> Plot {
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let colors = palette(cx);
        let height = self.scaled(TEXT_MICRO.line_height);
        let gap = self.scaled(SPACE_TIGHT);
        let inset = self.scaled(SPACE_S1);
        let mut plot = Plot {
            left: 0.,
            right: w,
            top: inset.min(h * 0.25),
            bottom: h - inset.min(h * 0.25),
            count: self.data.labels.len(),
            rtl,
        };
        if !self.chart.axes || h < height * 3. {
            return plot;
        }
        let format = self.chart.axis_format.unwrap_or(self.chart.format);
        let scale = &self.data.scale;
        let ticks: Vec<_> = scale
            .ticks
            .iter()
            .map(|&value| {
                let text = shape(format(value).into(), TEXT_MICRO, colors.text_muted, window);
                (value, text)
            })
            .collect();
        let width = ticks
            .iter()
            .map(|(_, t)| f32::from(t.width))
            .fold(0., f32::max);
        let show_y = width + gap < w * 0.45;
        if show_y {
            if rtl {
                plot.left += width + gap;
            } else {
                plot.right -= width + gap;
            }
        }
        let labels: Vec<_> = self
            .data
            .labels
            .iter()
            .map(|name| shape(name.clone(), TEXT_MICRO, colors.text_muted, window))
            .collect();
        let widest = labels.iter().map(|t| f32::from(t.width)).fold(0., f32::max);
        plot.top = (height / 2.).max(inset);
        plot.bottom = h - if widest > 0. {
            height + inset
        } else {
            height / 2.
        };
        let stroke = (self.scaled(STROKE_DIVIDER) * 0.5).max(1.);
        let mut last = h + height;
        for (value, text) in ticks {
            if value < scale.min || value > scale.max {
                continue;
            }
            let y = plot.y(scale, value);
            if last - y < height {
                continue;
            }
            last = y;
            let line = self.rect(plot.left, y, plot.right - plot.left, stroke);
            window.paint_quad(fill(line, colors.divider()));
            if show_y {
                let x = if rtl {
                    width - f32::from(text.width)
                } else {
                    plot.right + gap
                };
                let origin = self.at(x, y - height / 2.);
                let _ = text.paint(origin, px(height), TextAlign::Left, None, window, cx);
            }
        }
        let stride = if self.chart.stride == 0 {
            plot.stride(widest + self.scaled(SPACE_COMPACT))
        } else {
            self.chart.stride
        };
        let mut edge = if rtl { plot.right } else { plot.left };
        for i in (0..labels.len()).step_by(stride) {
            let line = &labels[i];
            let width = f32::from(line.width);
            if width > plot.right - plot.left {
                continue;
            }
            let x = (plot.x(i) - width * 0.5).clamp(plot.left, (plot.right - width).max(plot.left));
            if (rtl && x + width > edge) || (!rtl && x < edge) {
                continue;
            }
            edge = if rtl { x - gap } else { x + width + gap };
            let origin = self.at(x, plot.bottom + inset);
            let _ = line.paint(origin, px(height), TextAlign::Left, None, window, cx);
        }
        plot
    }

    fn bars(&self, plot: Plot, window: &mut Window) {
        let frame = self.data;
        let n = frame.rows.len();
        let max = self.scaled(METRIC_CHART_BAR_MAX);
        let single = (plot.band() * 0.62).min(max);
        let span = if n == 1 {
            single
        } else {
            (plot.band() * 0.76).min(max * n as f32)
        };
        let gap = self
            .scaled(SPACE_MICRO)
            .min(span * 0.12 / n.saturating_sub(1).max(1) as f32);
        let grouped = (span - gap * (n - 1) as f32) / n as f32;
        let width = mix(grouped, single, frame.stack);
        for i in 0..plot.count {
            let mut ends = [0.; 2];
            let mut outer = [None; 2];
            for (s, row) in frame.rows.iter().enumerate() {
                if row[i] != 0. {
                    outer[usize::from(row[i] > 0.)] = Some(s);
                }
            }
            for (s, row) in frame.rows.iter().enumerate() {
                let value = row[i];
                if value == 0. {
                    continue;
                }
                let side = usize::from(value > 0.);
                let start = ends[side] * frame.stack as f64;
                ends[side] += value;
                let a = plot.y(&frame.scale, start);
                let b = plot.y(&frame.scale, start + value);
                let height = (a - b).abs();
                if height < 0.5 || width < 0.5 {
                    continue;
                }
                let slot = if plot.rtl { n - 1 - s } else { s };
                let offset = slot as f32 * (grouped + gap) - span * 0.5;
                let x = plot.x(i) + mix(offset, -single * 0.5, frame.stack);
                let color = self.color(s, i).opacity(self.alpha(i) * frame.opacity[s]);
                let bounds = self.rect(x, a.min(b), width, height);
                let radius = METRIC_CHART_BAR_CORNER
                    * if outer[side] == Some(s) {
                        1.
                    } else {
                        1. - frame.stack
                    };
                if radius <= Pixels::ZERO {
                    window.paint_quad(fill(bounds, color));
                } else {
                    // Clip the inner pair of G2 corners at the zero line or stack seam.
                    let extra = self.scaled(radius).min(width / 2.).min(height);
                    let y = if value > 0. { b } else { a - extra };
                    let face = self.rect(x, y, width, height + extra);
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        Curve::Uniform(radius).paint(face, color, window);
                    });
                }
            }
        }
    }

    fn lines(&self, plot: Plot, window: &mut Window, cx: &App) {
        let frame = self.data;
        let base = plot.y(&frame.scale, 0.);
        let radius = self.scaled(METRIC_CHART_POINT);
        let width = self.scaled(METRIC_CHART_LINE);
        let series: Vec<_> = frame
            .rows
            .iter()
            .map(|row| {
                let ys: Vec<_> = row.iter().map(|&v| plot.y(&frame.scale, v)).collect();
                let slopes = model::tangents(&ys);
                (ys, slopes)
            })
            .collect();
        let last = plot.count - 1;
        let trace = |path: &mut PathBuilder, s: usize| {
            let (ys, slopes) = &series[s];
            path.move_to(self.at(plot.x(0), ys[0]));
            for i in 0..last {
                let x = plot.x(i);
                let next = plot.x(i + 1);
                let to = self.at(next, ys[i + 1]);
                if frame.smooth == 0. {
                    path.line_to(to);
                    continue;
                }
                let delta = ys[i + 1] - ys[i];
                let a = mix(delta, slopes[i], frame.smooth);
                let b = mix(delta, slopes[i + 1], frame.smooth);
                let step = (next - x) / 3.;
                path.cubic_bezier_to(
                    to,
                    self.at(x + step, ys[i] + a / 3.),
                    self.at(next - step, ys[i + 1] - b / 3.),
                );
            }
        };
        let start = plot.x(0);
        let end = plot.x(last);
        let edge = mix(start, end, frame.reveal);
        let pad = radius * 2.5;
        let clip = self.rect(
            start.min(edge) - pad,
            plot.top - pad,
            (edge - start).abs() + pad * 2.,
            plot.bottom - plot.top + pad * 2.,
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            if last > 0 && frame.area > 0. {
                let top = if series.len() == 1 { 0.20 } else { 0.14 };
                for (s, color) in self.colors.iter().enumerate() {
                    let mut path = PathBuilder::fill();
                    trace(&mut path, s);
                    path.line_to(self.at(end, base));
                    path.line_to(self.at(start, base));
                    path.close();
                    let alpha = top * frame.area * frame.opacity[s];
                    let gradient = linear_gradient(
                        180.,
                        linear_color_stop(color.opacity(alpha), 0.),
                        linear_color_stop(color.opacity(0.), 1.),
                    );
                    if let Ok(shape) = path.build() {
                        window.paint_path(shape, gradient);
                    }
                }
            }
            if last > 0 {
                for (s, color) in self.colors.iter().enumerate() {
                    let mut path = PathBuilder::stroke(px(width));
                    if let PathStyle::Stroke(style) = &mut path.style {
                        style.line_cap = LineCap::Round;
                        style.line_join = LineJoin::Round;
                    }
                    trace(&mut path, s);
                    if let Ok(shape) = path.build() {
                        let alpha = frame.opacity[s] * (1. - 0.2 * self.strength);
                        window.paint_path(shape, color.opacity(alpha));
                    }
                }
            }
            let ring = palette(cx).surface;
            for (s, (ys, _)) in series.iter().enumerate() {
                for (i, &y) in ys.iter().enumerate() {
                    let selected = self.selected == Some(i);
                    let dot = if last == 0 { 1. } else { frame.dots };
                    let focus = if selected { self.strength } else { 0. };
                    let r = radius * mix(dot, 1.5, focus);
                    if r <= 0.1 {
                        continue;
                    }
                    let alpha = frame.opacity[s] * self.alpha(i) * (dot + focus).min(1.);
                    let circle = |radius| {
                        self.rect(plot.x(i) - radius, y - radius, radius * 2., radius * 2.)
                    };
                    Curve::Pill.paint(circle(r + width * 0.75), ring.opacity(alpha), window);
                    Curve::Pill.paint(circle(r), self.color(s, i).opacity(alpha), window);
                }
            }
        });
    }
}

fn shape(text: SharedString, role: TextStyle, color: Hsla, window: &Window) -> ShapedLine {
    let text = if text.contains(['\n', '\r']) {
        text.replace(['\n', '\r'], " ").into()
    } else {
        text
    };
    let mut style = window.text_style();
    style.font_weight = role.metrics().2;
    style.color = color;
    let size = ui_length(role.size).to_pixels(window.rem_size());
    let runs = [style.to_run(text.len())];
    window.text_system().shape_line(text, size, &runs, None)
}

impl Ink<'_> {
    fn bubble(&self, plot: Plot, i: usize, window: &mut Window, cx: &mut App) {
        let colors = palette(cx);
        let muted = colors.text_muted.opacity(self.strength);
        let ink = colors.text.opacity(self.strength);
        let pad = self.scaled(SPACE_COMPACT);
        let gap = self.scaled(SPACE_TIGHT);
        let dot = self.scaled(METRIC_CHART_LEGEND_DOT);
        let name_h = self.scaled(TEXT_SETTINGS_FOOTNOTE.line_height);
        let single = self.chart.series.len() == 1;
        let row_h = if single {
            self.scaled(TEXT_NAV_TITLE.line_height)
        } else {
            self.scaled(TEXT_ACTION.line_height)
        };
        let label = shape(
            self.data.labels[i].clone(),
            TEXT_SETTINGS_FOOTNOTE,
            muted,
            window,
        );
        let mut width = f32::from(label.width);
        let mut lines = Vec::new();
        for series in &self.chart.series {
            let title = shape(series.label.clone(), TEXT_SETTINGS_FOOTNOTE, muted, window);
            let value = series
                .points
                .get(i)
                .map(|p| p.value)
                .filter(|v| v.is_finite())
                .unwrap_or(0.);
            let role = if single { TEXT_NAV_TITLE } else { TEXT_ACTION };
            let text = shape((self.chart.format)(value).into(), role, ink, window);
            let extra = if single {
                0.
            } else {
                dot + gap + f32::from(title.width) + pad
            };
            width = width.max(extra + f32::from(text.width));
            lines.push((title, text));
        }
        let available = if plot.rtl {
            plot.right
        } else {
            plot.right + plot.left
        };
        let width = (width + 2. * pad).min(available);
        let height = name_h + row_h * lines.len() as f32 + 2. * gap;
        let x = (plot.x(i) - width / 2.).clamp(0., (available - width).max(0.));
        let y = if self.chart.behavior.annotation_above_chart {
            plot.top - height - gap
        } else {
            0.
        };
        let bounds = self.rect(x, y, width, height);
        let color = colors
            .surface
            .blend(colors.control_surface())
            .opacity(self.strength);
        Curve::Uniform(RADIUS_MD).paint(bounds, color, window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let origin = self.at(x + pad, y + gap);
            let _ = label.paint(origin, px(name_h), TextAlign::Left, None, window, cx);
            for (s, (title, text)) in lines.iter().enumerate() {
                let top = y + gap + name_h + s as f32 * row_h;
                let value_x = if single {
                    x + pad
                } else {
                    x + width - pad - f32::from(text.width)
                };
                if !single {
                    let rect = self.rect(x + pad, top + (row_h - dot) / 2., dot, dot);
                    Curve::Pill.paint(rect, self.color(s, i).opacity(self.strength), window);
                    let start = x + pad + dot + gap;
                    if value_x > start + gap {
                        let bounds = self.rect(start, top, value_x - start - gap, row_h);
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            let _ = title.paint(
                                bounds.origin,
                                px(row_h),
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    }
                }
                let origin = self.at(value_x, top);
                let _ = text.paint(origin, px(row_h), TextAlign::Left, None, window, cx);
            }
        });
    }
}

pub(super) fn draw(
    chart: &Cartesian,
    data: &Frame,
    bounds: Bounds<Pixels>,
    rtl: bool,
    selected: Option<usize>,
    strength: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Plot> {
    if data.labels.is_empty()
        || bounds.size.width <= Pixels::ZERO
        || bounds.size.height <= Pixels::ZERO
    {
        return None;
    }
    let colors = |frame: &Frame, cx: &App| {
        frame
            .colors
            .iter()
            .enumerate()
            .map(|(s, color)| color.unwrap_or_else(|| chart_color(s, cx)))
            .collect()
    };
    let ink = Ink {
        chart,
        data,
        origin: bounds.origin,
        unit: f32::from(window.rem_size()) / 16.,
        selected,
        strength,
        colors: colors(data, cx),
    };
    let plot = ink.axis(bounds, rtl, window, cx);
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        if let Some(i) = selected {
            let stroke = ink.scaled(STROKE_DIVIDER);
            let top = if chart.behavior.annotation_above_chart {
                plot.top
            } else {
                0.
            };
            let rect = ink.rect(plot.x(i) - stroke / 2., top, stroke, plot.bottom - top);
            window.paint_quad(fill(rect, palette(cx).text.opacity(0.3 * strength)));
        }
        if let Some(old) = data.outgoing.as_deref() {
            let old_plot = Plot {
                count: old.labels.len(),
                ..plot
            };
            let layer = Ink {
                data: old,
                selected: None,
                strength: 0.,
                colors: colors(old, cx),
                ..ink
            };
            if chart.bars {
                layer.bars(old_plot, window);
            } else {
                layer.lines(old_plot, window, cx);
            }
        }
        if chart.bars {
            ink.bars(plot, window);
        } else {
            ink.lines(plot, window, cx);
        }
    });
    if let Some(i) = selected {
        ink.bubble(plot, i, window, cx);
    }
    Some(plot)
}
