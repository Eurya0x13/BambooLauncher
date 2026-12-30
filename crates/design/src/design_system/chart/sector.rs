// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Adapted from MochiSectorChart.kt, ChartModel.kt and ChartSelection.kt.
//! The displayed geometry can animate while input remains on the target categories.
mod geometry;
mod motion;

use super::{ChartBehavior, ChartPoint, chart_color, format_value, selection};
use crate::design_system::{palette, tokens::*};
use geometry::{Ring, Slice, slices};
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, Pixels, Point, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point, px, size,
};
use motion::{Snapshot, Transition};
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
    rc::Rc,
    time::Instant,
};

type Center = Box<dyn FnOnce(Option<usize>, &mut Window, &mut App) -> AnyElement>;
type Select = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct SectorChart {
    id: ElementId,
    points: Vec<ChartPoint>,
    size: Pixels,
    ratio: f32,
    behavior: ChartBehavior,
    center: Option<Center>,
    change: Option<Select>,
    selection: Option<Rc<Cell<Option<usize>>>>,
    format: Box<dyn Fn(f64) -> String>,
}

impl SectorChart {
    pub fn new(id: impl Into<ElementId>, points: Vec<ChartPoint>) -> Self {
        Self {
            id: id.into(),
            points,
            size: METRIC_CHART_HEIGHT,
            ratio: 0.618,
            behavior: ChartBehavior {
                keep_selection: true,
                ..Default::default()
            },
            center: None,
            change: None,
            selection: None,
            format: Box::new(format_value),
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size.max(Pixels::ZERO);
        self
    }

    pub fn inner_radius_ratio(mut self, ratio: f32) -> Self {
        if ratio.is_finite() {
            self.ratio = ratio.clamp(0., 0.92);
        }
        self
    }

    /// Content width in logical pixels, using the same inset as the painted ring.
    pub fn center_width(&self) -> Pixels {
        let bounds = Bounds::new(Point::default(), size(self.size, self.size));
        Ring::new(bounds, 1., self.ratio).center_size()
    }

    pub fn behavior(mut self, behavior: ChartBehavior) -> Self {
        self.behavior = behavior;
        self
    }

    pub fn value_formatter(mut self, format: impl Fn(f64) -> String + 'static) -> Self {
        self.format = Box::new(format);
        self
    }

    pub fn center(
        mut self,
        center: impl FnOnce(Option<usize>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.center = Some(Box::new(center));
        self
    }

    /// Share the original point index with an interactive legend. After an external
    /// write, redraw the owner so the same pull and dim transitions run in either direction.
    pub fn selection(mut self, selected: Rc<Cell<Option<usize>>>) -> Self {
        self.selection = Some(selected);
        self
    }

    pub fn on_selection_change(
        mut self,
        change: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

struct State {
    selected: Rc<Cell<Option<usize>>>,
    transition: RefCell<Transition>,
}

impl RenderOnce for SectorChart {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let ratio = self.ratio;
        let behavior = self.behavior;
        let animate = behavior.animate
            && !cx.reduce_motion()
            && !window.is_a11y_active()
            && window.is_window_active()
            && window.is_visible();
        let state = window.with_element_namespace("sector-chart", |window| {
            window.use_keyed_state(self.id.clone(), cx, |_, _| State {
                selected: Rc::default(),
                transition: RefCell::new(Transition::new(now, ratio)),
            })
        });
        let mut data = Snapshot::default();
        for (i, p) in self.points.into_iter().enumerate() {
            data.labels.push(p.label);
            data.values.push(geometry::value(p.value));
            data.colors
                .push(p.color.unwrap_or_else(|| chart_color(i, cx)));
        }

        let state = state.read(cx);
        let index = self.selection.unwrap_or_else(|| state.selected.clone());
        let mut transition = state.transition.borrow_mut();
        let reset = !behavior.selectable
            || (!transition.target.labels.is_empty() && data.labels != transition.target.labels)
            || index
                .get()
                .is_some_and(|i| data.values.get(i).is_none_or(|v| *v == 0.));
        let clear = reset && index.take().is_some();
        let selected = index.get();
        let target = slices(&data.values);
        transition.update(data, ratio, now, animate);
        let (shown_ratio, old, current, moving) =
            transition.frame(now, selected, behavior.dim_alpha.clamp(0., 1.), animate);
        let scale = f32::from(window.rem_size()) / 16.;
        let side = ui_length(self.size).to_pixels(window.rem_size());
        let bounds = Bounds::new(Point::default(), size(side, side));
        let ring = Ring::new(bounds, scale, ratio);
        let labels = target
            .iter()
            .map(|s| {
                let name = &transition.target.labels[s.index];
                let amount = (self.format)(transition.target.values[s.index]);
                let percent = (s.sweep / TAU * 100.).round();
                format!("{name}, {amount}, {percent}%")
            })
            .collect::<Vec<_>>();
        drop(transition);

        if clear && let Some(callback) = self.change.clone() {
            window.defer(cx, move |window, cx| callback(None, window, cx));
        }
        let view = window.current_view();
        let select: Select = Rc::new(move |next, window, cx| {
            if index.replace(next) == next {
                return;
            }
            if let Some(callback) = &self.change {
                callback(next, window, cx);
            }
            cx.notify(view);
        });

        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if moving {
                    crate::design_system::motion::repaint_visible(bounds, window);
                }
                let ring = Ring::new(bounds, scale, shown_ratio);
                if let Some(old) = old {
                    old.paint(ring, window);
                }
                current.paint(ring, window);
            },
        )
        .absolute()
        .inset_0();

        let mut root = div()
            .id(self.id)
            .role(Role::Group)
            .tab_group()
            .relative()
            .flex()
            .flex_none()
            .size(side)
            .items_center()
            .justify_center()
            .child(paint);
        let node_size = ui_length(BUTTON_LARGE)
            .to_pixels(window.rem_size())
            .min(side);
        let focus = palette(cx).focus_ring;
        for (slice, label) in target.iter().zip(labels) {
            let i = slice.index;
            let mid = ring.midpoint(*slice);
            let start = |v: Pixels| (v - node_size * 0.5).clamp(Pixels::ZERO, side - node_size);
            let node = div()
                .id(("sector", i))
                .absolute()
                .size(node_size)
                .left(start(mid.x))
                .top(start(mid.y))
                .aria_label(label);
            let node = if behavior.selectable && behavior.keep_selection {
                let choose = select.clone();
                node.role(Role::Button)
                    .tab_index(i as isize)
                    .aria_selected(selected == Some(i))
                    .focus_visible(move |style| {
                        style
                            .rounded_full()
                            .border(STROKE_FOCUS)
                            .border_color(focus)
                    })
                    .on_click(move |event, window, cx| {
                        if matches!(event, ClickEvent::Keyboard(_)) {
                            choose((selected != Some(i)).then_some(i), window, cx);
                            cx.stop_propagation();
                        }
                    })
            } else {
                node.role(Role::ListItem)
            };
            root = root.child(node);
        }

        if let Some(center) = self.center {
            let limit = ring.center_size().min(side);
            root = root.child(
                div()
                    .max_w(limit)
                    .max_h(limit)
                    .min_w_0()
                    .child(center(selected, window, cx)),
            );
        }
        if target.is_empty() || !behavior.selectable {
            return root;
        }
        selection::interact(
            root,
            behavior,
            selected,
            move |at, bounds| Ring::new(bounds, scale, ratio).hit(at, &target),
            move |next, window, cx| select(next, window, cx),
        )
    }
}
