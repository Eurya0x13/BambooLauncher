// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! GPUI port of MochiBarChart, MochiLineChart and the shared CartesianChartFrame.
mod model;
mod paint;

use super::{ChartBehavior, ChartSeries, chart_color, format_value, selection};
use crate::design_system::{Curve, Spring, palette, tokens::*};
use gpui_kit::base::LayoutDirection;
use gpui_kit::{
    App, Bounds, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, px,
};
use model::{Frame, Plot, Transition};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

type Change = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BarArrangement {
    Grouped,
    Stacked,
}

struct Cartesian {
    id: ElementId,
    series: Vec<ChartSeries>,
    height: Pixels,
    behavior: ChartBehavior,
    bars: bool,
    stacked: bool,
    area: bool,
    smooth: bool,
    dots: bool,
    zero: bool,
    axes: bool,
    ticks: usize,
    stride: usize,
    format: fn(f64) -> String,
    axis_format: Option<fn(f64) -> String>,
    change: Option<Change>,
}

macro_rules! chart {
    ($name:ident, $bars:expr) => {
        #[derive(IntoElement)]
        pub struct $name(Cartesian);

        impl $name {
            pub fn new(id: impl Into<ElementId>, series: Vec<ChartSeries>) -> Self {
                Self(Cartesian {
                    id: id.into(),
                    series,
                    height: METRIC_CHART_HEIGHT,
                    behavior: ChartBehavior::default(),
                    bars: $bars,
                    stacked: false,
                    area: false,
                    smooth: false,
                    dots: false,
                    zero: false,
                    axes: true,
                    ticks: 4,
                    stride: 0,
                    format: format_value,
                    axis_format: None,
                    change: None,
                })
            }

            pub fn height(mut self, height: Pixels) -> Self {
                self.0.height = height.max(Pixels::ZERO);
                self
            }

            pub fn behavior(mut self, behavior: ChartBehavior) -> Self {
                self.0.behavior = behavior;
                self
            }

            pub fn axes(mut self, visible: bool) -> Self {
                self.0.axes = visible;
                self
            }

            pub fn y_tick_count(mut self, ticks: usize) -> Self {
                self.0.ticks = ticks;
                self
            }

            pub fn x_label_stride(mut self, stride: usize) -> Self {
                self.0.stride = stride;
                self
            }

            pub fn value_formatter(mut self, format: fn(f64) -> String) -> Self {
                self.0.format = format;
                self
            }

            pub fn axis_formatter(mut self, format: fn(f64) -> String) -> Self {
                self.0.axis_format = Some(format);
                self
            }

            pub fn on_selection_change(
                mut self,
                change: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
            ) -> Self {
                self.0.change = Some(Rc::new(change));
                self
            }
        }

        impl RenderOnce for $name {
            fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
                self.0.render(window, cx)
            }
        }
    };
}

chart!(BarChart, true);
chart!(LineChart, false);

impl BarChart {
    pub fn arrangement(mut self, arrangement: BarArrangement) -> Self {
        self.0.stacked = arrangement == BarArrangement::Stacked;
        self
    }
}

impl LineChart {
    pub fn smooth(mut self, enabled: bool) -> Self {
        self.0.smooth = enabled;
        self
    }

    pub fn area(mut self, enabled: bool) -> Self {
        self.0.area = enabled;
        self
    }

    pub fn points(mut self, enabled: bool) -> Self {
        self.0.dots = enabled;
        self
    }

    pub fn include_zero(mut self, enabled: bool) -> Self {
        self.0.zero = enabled;
        self
    }
}

fn mix(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

struct State {
    animation: RefCell<Transition>,
    selected: Cell<Option<usize>>,
    shown: Cell<Option<usize>>,
    strength: Cell<Spring>,
    plot: Cell<Option<Plot>>,
    focus: gpui_kit::FocusHandle,
}

impl Cartesian {
    fn describe(&self, frame: &Frame, i: usize) -> String {
        let mut labels = vec![frame.labels[i].to_string()];
        for series in &self.series {
            let value = series
                .points
                .get(i)
                .map(|p| p.value)
                .filter(|v| v.is_finite())
                .unwrap_or(0.);
            labels.push(format!("{} {}", series.label, (self.format)(value)));
        }
        labels.join(", ")
    }

    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let next = Frame::new(&self);
        let count = next.labels.len();
        let rtl = LayoutDirection::global(cx).is_rtl();
        let behavior = self.behavior;
        let animate = behavior.animate
            && !cx.reduce_motion()
            && !window.is_a11y_active()
            && window.is_window_active()
            && window.is_visible();
        let keyed = window.with_element_namespace(self.id.clone(), |window| {
            let key = if self.bars { "bar-chart" } else { "line-chart" };
            window.use_keyed_state(key, cx, |_, cx| {
                Rc::new(State {
                    animation: RefCell::new(Transition::new(next.clone(), self.bars, now)),
                    selected: Cell::new(None),
                    shown: Cell::new(None),
                    strength: Cell::new(Spring::rest(0., now)),
                    plot: Cell::new(None),
                    focus: cx.focus_handle().tab_stop(true),
                })
            })
        });
        let state = keyed.read(cx).clone();
        let (frame, replaced, moving) = state.animation.borrow_mut().advance(next, now, animate);
        if replaced || !behavior.selectable || count == 0 {
            state.shown.set(None);
            if state.selected.take().is_some()
                && let Some(change) = self.change.clone()
            {
                window.defer(cx, move |window, cx| change(None, window, cx));
            }
        }
        let selected = state.selected.get();
        let target = if selected.is_some() { 1. } else { 0. };
        let strength = if animate {
            state.strength.get().aim(target, now, MOTION_FAST)
        } else {
            Spring::rest(target, now)
        };
        state.strength.set(strength);
        let moving = moving || strength.moving(now);
        let alpha = strength.position(now).clamp(0., 1.);
        if selected.is_some() || alpha == 0. {
            state.shown.set(selected);
        }
        let shown = state.shown.get();
        let mut root = div()
            .id(self.id.clone())
            .role(Role::List)
            .relative()
            .w_full()
            .flex_none()
            .h(ui_length(self.height));
        if let Some(i) = selected {
            root = root.aria_label(self.describe(&frame, i));
        }
        if window.is_a11y_active() {
            let nodes = (0..count).map(|i| {
                div()
                    .id(("category", i))
                    .role(Role::ListItem)
                    .aria_label(self.describe(&frame, i))
                    .aria_selected(selected == Some(i))
                    .flex_1()
                    .h_full()
            });
            let mut group = div().absolute().inset_0().flex();
            if rtl {
                group = group.flex_row_reverse();
            }
            root = root.child(group.children(nodes));
        }
        if behavior.selectable && count > 0 {
            let view = window.current_view();
            let input = state.clone();
            let change = self.change.clone();
            let select: Change = Rc::new(move |index, window, cx| {
                let index = index.filter(|&i| i < count);
                if input.selected.replace(index) != index {
                    if let Some(change) = &change {
                        change(index, window, cx);
                    }
                    cx.notify(view);
                }
            });
            let hit = state.clone();
            let pointer = select.clone();
            root = selection::interact(
                root,
                behavior,
                selected,
                move |point, bounds| hit.plot.get()?.index(f32::from(point.x - bounds.left())),
                move |index, window, cx| pointer(index, window, cx),
            );
            let ring = gpui_kit::BoxShadow {
                color: palette(cx).focus_ring,
                offset: gpui_kit::Point::default(),
                blur_radius: Pixels::ZERO,
                spread_radius: STROKE_FOCUS,
                inset: true,
            };
            root = root
                .track_focus(&state.focus)
                .focus_visible(move |style| style.shadow(vec![ring]))
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let index = match event.keystroke.key.as_str() {
                        "left" | "right" => {
                            let forward = (event.keystroke.key == "right") != rtl;
                            Some(match selected {
                                None if forward => 0,
                                None => count - 1,
                                Some(i) if forward => (i + 1).min(count - 1),
                                Some(i) => i.saturating_sub(1),
                            })
                        }
                        "home" => Some(0),
                        "end" => Some(count - 1),
                        "escape" if selected.is_some() => None,
                        _ => return,
                    };
                    select(index, window, cx);
                    cx.stop_propagation();
                });
        }
        root.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    if moving {
                        crate::design_system::motion::repaint_visible(bounds, window);
                    }
                    let plot = paint::draw(&self, &frame, bounds, rtl, shown, alpha, window, cx);
                    state.plot.set(plot);
                },
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests;
