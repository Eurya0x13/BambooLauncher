// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiExpandableText.kt and ExpandableTextLayout.kt.

mod stream;
pub use stream::{StreamingText, streaming_text};

use crate::design_system::{Button, motion::response::Spring, palette, smooth, tokens::*};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, Entity, FontWeight,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement as _, Pixels,
    RenderOnce, SharedString, Style, Styled as _, StyledText, TextRun, Window, div, px, relative,
    size,
};
use std::{cell::Cell, time::Instant};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, IntoElement)]
pub struct ExpandableText {
    id: ElementId,
    text: SharedString,
    expand: SharedString,
    collapse: SharedString,
    lines: usize,
}

pub fn expandable_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    expand: impl Into<SharedString>,
    collapse: impl Into<SharedString>,
) -> ExpandableText {
    ExpandableText {
        id: id.into(),
        text: text.into(),
        expand: expand.into(),
        collapse: collapse.into(),
        lines: 3,
    }
}

impl ExpandableText {
    pub fn lines(mut self, count: usize) -> Self {
        self.lines = count.max(1);
        self
    }
}

struct State {
    text: SharedString,
    expanded: bool,
    progress: Cell<Spring>,
}

impl RenderOnce for ExpandableText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| State {
            text: self.text.clone(),
            expanded: false,
            progress: Cell::new(Spring::rest(0.)),
        });
        if state.read(cx).text != self.text {
            state.update(cx, |s, _| {
                s.text = self.text.clone();
                s.expanded = false;
                s.progress.set(Spring::rest(0.));
            });
        }
        let value = state.read(cx);
        let target = f32::from(value.expanded);
        let mut spring = value.progress.get();
        if cx.reduce_motion() || window.is_a11y_active() {
            spring = Spring::rest(target);
        } else {
            spring.advance(
                Instant::now(),
                target,
                MOTION_SETTLE.as_secs_f32(),
                1.,
                0.001,
            );
        }
        if spring.running() {
            window.request_animation_frame();
        }
        value.progress.set(spring);
        MeasuredText {
            input: self,
            state,
            progress: spring.frame.position.clamp(0., 1.),
        }
    }
}

struct MeasuredText {
    input: ExpandableText,
    state: Entity<State>,
    progress: f32,
}

#[derive(Clone)]
struct Metrics {
    style: gpui_kit::TextStyle,
    font: Pixels,
    row: Pixels,
}

struct Plan {
    height: Pixels,
    row: Pixels,
    count: usize,
    expand_x: Pixels,
    expand_width: Pixels,
    collapse_width: Pixels,
    collapse_x: Pixels,
    collapse_y: Pixels,
    mask: Option<(std::ops::Range<usize>, Pixels)>,
}

impl ExpandableText {
    fn plan(&self, width: Pixels, progress: f32, window: &Window, text: &Metrics) -> Plan {
        let mut style = text.style.clone();
        let font = text.font;
        let row = text.row;
        let run = style.to_run(self.text.len());
        let shaped = window
            .text_system()
            .shape_text(self.text.clone(), font, &[run], Some(width), None)
            .unwrap_or_default();
        let mut count = 0;
        let mut end = px(0.);
        let mut cutoff = px(0.);
        let mut range = 0..0;
        let mut offset = 0;
        for line in shaped {
            let mut start = 0;
            for stop in line
                .wrap_boundaries()
                .iter()
                .map(|boundary| line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index)
                .chain([line.len()])
            {
                count += 1;
                if count == self.lines || stop == line.len() {
                    end = line
                        .position_for_index(stop, row)
                        .map_or(width, |point| point.x);
                    if count == self.lines {
                        cutoff = end;
                        range = offset + start..offset + stop;
                    }
                }
                start = stop;
            }
            offset += line.len() + 1;
        }
        let mut plan = Plan {
            height: row * count,
            row,
            count,
            expand_x: px(0.),
            expand_width: px(0.),
            collapse_width: px(0.),
            collapse_x: px(0.),
            collapse_y: px(0.),
            mask: None,
        };
        if count <= self.lines {
            return plan;
        }
        style.font_weight = FontWeight::MEDIUM;
        let label_width = |label: &SharedString| {
            window
                .text_system()
                .layout_line(label.clone(), font, &[style.to_run(label.len())], None)
                .width
                .min(width)
        };
        let gap = row * 0.3;
        let after = |x: Pixels| if x > px(0.) { x + gap } else { x };
        plan.expand_width = label_width(&self.expand);
        plan.collapse_width = label_width(&self.collapse);
        let limit = width - plan.expand_width;
        plan.expand_x = after(cutoff).min(limit);
        if after(cutoff) > limit {
            plan.mask = Some((range, limit - gap));
        }
        if after(end) + plan.collapse_width <= width {
            plan.collapse_x = after(end);
        } else {
            plan.height += row;
        }
        plan.collapse_y = plan.height - row;
        let collapsed = row * self.lines;
        plan.height = collapsed + (plan.height - collapsed) * progress;
        plan
    }
}

impl MeasuredText {
    // Only the tail changes opacity. The shape of the full paragraph is stable while clipped.
    fn body(&self, plan: &Plan, window: &Window) -> StyledText {
        let text = &self.input.text;
        let mut body = StyledText::new(text.clone());
        if let Some((range, edge)) = &plan.mask
            && self.progress < 1.
            && let Some(last) = text.get(range.clone())
        {
            let style = window.text_style();
            let font = style.font_size.to_pixels(window.rem_size());
            let line = window.text_system().layout_line(
                last.to_owned(),
                font,
                &[style.to_run(last.len())],
                None,
            );
            let mut runs: Vec<TextRun> = Vec::new();
            if range.start > 0 {
                runs.push(style.to_run(range.start));
            }
            for (i, group) in last.grapheme_indices(true) {
                let center = (line.x_for_index(i) + line.x_for_index(i + group.len())) * 0.5;
                let fade = 1. - smooth((*edge - center) / (plan.row * 1.5));
                let mut run = style.to_run(group.len());
                run.color = run
                    .color
                    .opacity(1. - fade * (1. - smooth((self.progress - 0.25) / 0.75)));
                runs.push(run);
            }
            if range.end < text.len() {
                runs.push(style.to_run(text.len() - range.end));
            }
            body = body.with_runs(runs);
        }
        body
    }
}

impl Element for MeasuredText {
    type RequestLayoutState = Metrics;
    type PrepaintState = AnyElement;

    fn id(&self) -> Option<ElementId> {
        Some(self.input.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Metrics) {
        // Taffy may call the measurement closure after the inherited style is gone.
        let metrics = Metrics {
            style: window.text_style(),
            font: window.text_style().font_size.to_pixels(window.rem_size()),
            row: window.pixel_snap(window.line_height()),
        };
        let text = metrics.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let input = self.input.clone();
        let progress = self.progress;
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known
                .width
                .unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(width) => width,
                    _ => window.viewport_size().width,
                })
                .max(px(1.));
            size(width, input.plan(width, progress, window, &text).height)
        });
        (id, metrics)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        metrics: &mut Metrics,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let plan = self
            .input
            .plan(bounds.size.width, self.progress, window, metrics);
        let mut frame = div().relative().size_full().overflow_hidden().child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .child(self.body(&plan, window)),
        );
        if plan.count > self.input.lines {
            // A normal button centers its label in BUTTON_MEDIUM. Align ink directly
            // to the text baseline instead, with one persistent, independently placed
            // control following the visible edge as the paragraph opens and closes.
            let closed = (
                plan.expand_x,
                plan.row * (self.input.lines - 1),
                plan.expand_width,
                &self.input.expand,
            );
            let open = (
                plan.collapse_x,
                plan.collapse_y,
                plan.collapse_width,
                &self.input.collapse,
            );
            let (x, y, width, label) = if self.progress < 0.5 { closed } else { open };
            let alpha = smooth((2. * self.progress - 1.).abs());
            frame = frame.child(
                div()
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(width)
                    .h(plan.row)
                    .line_height(plan.row)
                    .text_size(metrics.font)
                    .whitespace_nowrap()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette(cx).accent)
                    .opacity(alpha)
                    .child(label.clone()),
            );
            let state = self.state.clone();
            let (left, top, width, label) = if state.read(cx).expanded {
                open
            } else {
                closed
            };
            let row = plan.row;
            let top = top.min((bounds.size.height - row).max(Pixels::ZERO));
            let scale = row / ui_length(BUTTON_MEDIUM).to_pixels(window.rem_size());
            let action = Button::animated(
                "toggle",
                label.clone(),
                MOTION_FAST.as_millis() as u64,
                move |_| div().h(row).w(width),
            )
            .layout_scale(scale)
            .on_click(move |_, _, cx| {
                state.update(cx, |s, cx| {
                    s.expanded = !s.expanded;
                    cx.notify();
                })
            });
            frame = frame.child(div().absolute().left(left).top(top).child(action));
        }
        let mut child = frame.into_any_element();
        child.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        child
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Metrics,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}
