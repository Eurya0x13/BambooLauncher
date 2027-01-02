//! An indexed wheel with one fixed selection indicator and one keyboard focus.
mod motion;
mod projection;
mod years;

use super::*;
use crate::design_system::{AxisDrag, Continuous as _, Curve, gesture_tuning, skeleton_pulse};
use bamboo_design::pointer::axis_drag;
use gpui_kit::base::GlobalState;
use gpui_kit::{
    App, AppContext as _, ClickEvent, EntityId, FocusHandle, HitboxBehavior, KeyDownEvent,
    PointerEvent, PointerKind, Render, RenderOnce, Role, ScrollDelta,
    StatefulInteractiveElement as _, TouchPhase, WeakEntity, canvas,
};
use motion::{Drag, Motion};
use projection::Band;
pub(super) use projection::Projection;
use std::time::Instant;
use years::Years;

#[derive(Clone)]
pub(super) struct Source {
    pub owner: WeakEntity<AppShell>,
    pub id: EntityId,
    pub directory: Arc<[Version]>,
    pub query: String,
    pub kind: Option<VersionKind>,
    pub game: Option<Version>,
    pub pending: Option<String>,
    pub java: Option<u8>,
    pub loading_java: bool,
    pub width: f32,
    pub projection: Projection,
}

#[derive(IntoElement)]
pub(super) struct Wheel {
    pub source: Source,
    pub controls: Div,
    pub no_results: Div,
}

struct Roller {
    #[cfg(target_os = "android")]
    ticks: bamboo_design::android::Ticks,
    focus: FocusHandle,
    drag: Option<Drag>,
    source: Source,
    indices: Vec<usize>,
    empty: bool,
    pinned: Option<Version>,
    latest: Option<usize>,
    motion: Motion,
    years: Option<Years>,
}

fn java_label(number: Option<u8>, loading: bool, cx: &App) -> Div {
    let value = if loading {
        let bar = div()
            .w(ui_length(METRIC_PLACEHOLDER_SHORT))
            .h(ui_length(METRIC_PLACEHOLDER_LINE))
            .bg(palette(cx).text_muted.opacity(0.26))
            .g2(Curve::Pill);
        skeleton_pulse("game-java-loading", bar, cx)
    } else {
        let text = number.map_or_else(|| "—".into(), |v| v.to_string());
        div().child(text).into_any_element()
    };

    // Keep the caption centered as the placeholder becomes a one- or two-digit version.
    row()
        .h(ui_length(TEXT_LABEL.line_height))
        .gap(ui_length(SPACE_S1))
        .whitespace_nowrap()
        .child("Java")
        .child(
            row()
                .flex_none()
                .w(ui_length(SPACE_S5))
                .justify_center()
                .child(value),
        )
}

impl Roller {
    fn new(source: Source, focus: FocusHandle) -> Self {
        let mut indices = filtered_versions(&source.directory, source.kind, &source.query);
        let empty = indices.is_empty();
        let latest = source
            .directory
            .iter()
            .position(|game| version_kind(game) == VersionKind::Release);
        // Keep the last explicit choice above search results. Typing alone never
        // changes the installation target, even when the result set is empty.
        let active = source.game.as_ref().and_then(|game| {
            indices
                .iter()
                .position(|&i| source.directory[i].id == game.id)
        });
        let pinned = if active.is_none() || !source.query.is_empty() {
            if let Some(i) = active {
                indices.remove(i);
            }
            source.game.clone()
        } else {
            None
        };
        if pinned.is_some() {
            indices.insert(0, source.directory.len());
        }
        let initial = if pinned.is_some() {
            0
        } else {
            active.unwrap_or(0)
        };
        let mut this = Self {
            #[cfg(target_os = "android")]
            ticks: Default::default(),
            years: Years::new(&source.directory, &indices, &source.query),
            focus,
            drag: None,
            motion: Motion::new(initial, indices.len().saturating_sub(1)),
            source,
            indices,
            empty,
            pinned,
            latest,
        };
        // A fresh manifest may replace the disk preview during a gesture.
        if let Some(id) = &this.source.pending
            && let Some(i) = (0..this.indices.len()).find(|&i| &this.version(i).id == id)
        {
            this.motion.select(i, Instant::now());
        }
        this
    }

    fn version(&self, i: usize) -> &Version {
        self.source
            .directory
            .get(self.indices[i])
            .or(self.pinned.as_ref())
            .expect("a pinned row carries its version")
    }

    fn input(&mut self, change: impl FnOnce(&mut Motion), cx: &mut Context<Self>) {
        if self.indices.is_empty() {
            return;
        }
        change(&mut self.motion);
        let target = self.version(self.motion.target);
        let _ = self.source.owner.update(cx, |view, _| {
            if let Some(wizard) = &mut view.wizard
                && wizard.query.entity_id() == self.source.id
                && wizard.step == Step::Game
                && wizard
                    .pending_game
                    .as_ref()
                    .is_none_or(|v| v.id != target.id)
            {
                wizard.pending_game = Some(target.clone());
            }
        });
        cx.notify();
    }

    fn settle(&self, window: &Window, cx: &mut Context<Self>) {
        let owner = self.source.owner.clone();
        let id = self.source.id;
        let target = self.version(self.motion.target).id.clone();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |view, cx| {
                if view.route == Route::Create
                    && let Some(wizard) = &view.wizard
                    && wizard.query.entity_id() == id
                    && wizard.pending_game.as_ref().is_some_and(|v| v.id == target)
                {
                    view.commit_game_wheel(window, cx);
                }
            });
        });
    }

    fn item(
        &self,
        index: usize,
        band: Band,
        rail: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let data = &self.source;
        let game = self.version(index);
        let kind = version_kind(game);
        let c = palette(cx);
        let ink = c.text_muted.blend(c.text.opacity(band.emphasis));
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        // Cache one measurement per version, even while the projected size changes.
        let measured = line_width(&game.id, px(64.), &style, window);
        let width = (data.width - rail - 148.).max(64.);
        let size = band.size.min((64. * width / measured.max(1.)).max(14.));
        let label = div()
            .min_w_0()
            .truncate()
            .text_color(ink)
            .text_size(units(size))
            .line_height(units(band.height))
            .font_weight(FontWeight::SEMIBOLD)
            .child(game.id.clone());
        let caption = if self.latest.is_some_and(|i| data.directory[i].id == game.id) {
            tr!("最新正式版")
        } else {
            kind.label()
        };
        let preview = index != self.motion.target
            || data
                .game
                .as_ref()
                .is_some_and(|current| current.id != game.id);
        let detail = band.emphasis > 0.22;
        row()
            .id(("wheel-game", index))
            .absolute()
            .top(units(band.top))
            .left(units(22.))
            .right_0()
            .h(units(band.height))
            .overflow_hidden()
            .opacity(band.opacity)
            .gap(ui_length(SPACE_S4))
            .child(label)
            .children((detail || data.kind.is_none()).then(|| {
                TEXT_LABEL.apply(
                    column()
                        .gap_0()
                        .items_center()
                        .text_color(c.text_muted)
                        .opacity(if data.kind.is_none() {
                            1.
                        } else {
                            band.emphasis
                        })
                        .child(div().truncate().child(caption))
                        .when(detail && band.height >= 42., |labels| {
                            labels.child(java_label(data.java, preview || data.loading_java, cx))
                        }),
                )
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus.focus(window, cx);
                let touch = matches!(event, ClickEvent::Touch(tap) if !tap.long_press)
                    && index != this.motion.target;
                this.input(|m| m.select(index, Instant::now()), cx);
                this.motion.track_touch(touch);
                cx.stop_propagation();
            }))
    }

    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && drag.moved
        {
            self.motion.select(drag.initial, Instant::now());
        }
    }

    fn pointer(
        &mut self,
        e: &PointerEvent,
        stride: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let y = f32::from(e.event.position.y);
        match e.event.phase {
            TouchPhase::Started => {
                if self.drag.is_some() || GlobalState::is_in_deferred_context(cx) {
                    return false;
                }
                self.motion.track_touch(false);
                self.drag = Some(Drag::begin(self.motion.target, y, e.time_ns));
            }
            TouchPhase::Moved => {
                let Some(drag) = self.drag.as_mut() else {
                    return false;
                };
                if !drag.moved {
                    self.focus.focus(window, cx);
                    self.motion.track_touch(e.kind == PointerKind::Touch);
                }
                // Only preview during the stroke. A cancellation must not change
                // the wizard's pending version or the target of its Next button.
                let delta = drag.update(y, stride, e.time_ns);
                self.motion.drag_by(delta, Instant::now());
                #[cfg(target_os = "android")]
                if self.motion.tick() {
                    self.ticks.tick(cx);
                }
            }
            TouchPhase::Ended => {
                let Some(drag) = self.drag.take() else {
                    return false;
                };
                if drag.moved {
                    let mut speed = drag.speed(e.time_ns);
                    if cx.reduce_motion() {
                        speed = 0.;
                    } else if e.kind == PointerKind::Touch {
                        let tuning = gesture_tuning(window);
                        let limit = tuning.max_fling_velocity / stride;
                        speed = speed.clamp(-limit, limit);
                        if speed.abs() * stride < tuning.min_fling_velocity {
                            speed = 0.;
                        }
                    }
                    self.input(|motion| motion.release(speed, Instant::now()), cx);
                }
            }
            TouchPhase::Cancelled => self.cancel_drag(),
        }
        cx.notify();
        true
    }
}

impl Render for Roller {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduced = cx.reduce_motion();
        if !window.is_window_active() {
            self.cancel_drag();
            if let Some(years) = &self.years {
                years.bar.cancel();
            }
        }
        let preview = self.years.as_ref().and_then(Years::preview);
        let target = preview.unwrap_or(self.motion.target);
        if preview.is_some() || !window.is_window_active() || !window.is_visible() {
            self.motion.track_touch(false);
        }
        if self.drag.is_none() && preview.is_none() {
            if self.motion.advance(Instant::now(), reduced) {
                self.settle(window, cx);
            }
            #[cfg(target_os = "android")]
            if self.motion.tick() {
                self.ticks.tick(cx);
            }
            if self.motion.moving() {
                window.request_animation_frame();
            }
        }

        let projection = self.source.projection;
        let stride = f32::from(units(projection.pitch).to_pixels(window.rem_size()));
        let position = if reduced || preview.is_some() {
            target as f32
        } else {
            self.motion.position
        };
        let center = position.round() as usize;
        let focused = self.focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let c = palette(cx);
        let mark_height = projection.pitch * if focused { 0.82 } else { 0.48 };
        let marker = row()
            .absolute()
            .left_0()
            .top(units(projection.center - mark_height * 0.5))
            .h(units(mark_height))
            .gap_0()
            .text_color(c.accent_ink)
            .child(
                div()
                    .w(ui_length(if focused {
                        METRIC_METER_THUMB
                    } else {
                        STROKE_SELECTION
                    }))
                    .h_full()
                    .bg(c.accent_ink.opacity(if focused { 1. } else { 0.6 }))
                    .g2(Curve::Pill),
            )
            .children(focused.then(|| sized_icon(IconName::ChevronRight, ICON_SMALL)));

        let mut body = div()
            .id("game-version-list")
            .role(Role::SpinButton)
            .aria_label(tr!("游戏版本"))
            .aria_value(self.version(target).id.clone())
            .aria_min_numeric_value(1.)
            .aria_max_numeric_value(self.indices.len() as f64)
            .aria_numeric_value((target + 1) as f64)
            .aria_numeric_value_step(1.)
            .track_focus(&self.focus)
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .cursor_pointer()
            .overflow_hidden()
            .child(marker);

        let rail = self
            .years
            .as_ref()
            .map_or(0., |years| years.bar.width(window));
        for i in center.saturating_sub(6)..(center + 7).min(self.indices.len()) {
            if let Some(band) = projection.band(i as f32 - position) {
                body = body.child(self.item(i, band, rail, window, cx));
            }
        }

        let owner = cx.weak_entity();
        let body = body
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hit, window, _| {
                        axis_drag(&hit, AxisDrag::Vertical, window, move |e, window, cx| {
                            owner
                                .update(cx, |this, cx| this.pointer(e, stride, window, cx))
                                .unwrap_or(false)
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers != Default::default()
                    || GlobalState::is_in_deferred_context(cx)
                {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if let Some(years) = &this.years {
                    if key == "escape" && years.bar.preview().is_some() {
                        years.bar.cancel();
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }

                    if matches!(key, "pageup" | "pagedown") {
                        let row = years.adjacent(this.motion.target, key == "pagedown");
                        years.bar.cancel();
                        this.drag = None;
                        if let Some(row) = row {
                            this.input(|m| m.select(row, Instant::now()), cx);
                        } else {
                            cx.notify();
                        }
                        cx.stop_propagation();
                        return;
                    }
                }
                let step = match key {
                    "up" => -1,
                    "down" => 1,
                    _ => return,
                };
                this.drag = None;
                if let Some(years) = &this.years {
                    years.bar.cancel();
                }
                this.input(|m| m.key_step(step, Instant::now()), cx);
                cx.stop_propagation();
            }))
            .on_scroll(cx.listener(move |this, e: &gpui_kit::ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(stride / 3.));
                if delta.y.abs() <= delta.x.abs() {
                    return;
                }
                let rows = -f32::from(delta.y) / stride;
                let now = Instant::now();
                this.drag = None;
                this.input(
                    |m| match e.delta {
                        ScrollDelta::Pixels(_) => m.pan(rows, now),
                        ScrollDelta::Lines(_) => {
                            let count = rows.abs().round().max(1.) * rows.signum();
                            m.step(count as isize, now);
                        }
                    },
                    cx,
                );
                cx.stop_propagation();
            }));

        let index = self.years.as_ref().map(|years| {
            years.bar.view(
                "version-year-index",
                tr!("发行年份"),
                years.group(target),
                cx.listener(|this, index: &usize, window, cx| {
                    this.focus.focus(window, cx);
                    this.drag = None;
                    if let Some(row) = this.years.as_ref().and_then(|years| years.row(*index))
                        && row != this.motion.target
                    {
                        // Keep the preview in place while the usual quiet period elapses.
                        this.input(|m| m.pan(row as f32 - m.position, Instant::now()), cx);
                    }
                }),
                window,
            )
        });
        bamboo_ui_widgets::index_bar::indexed_row(body, index, cx)
    }
}

impl RenderOnce for Wheel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let source = self.source;
        let cap = source.projection.height;
        // Key the handle, not the animated view. GPUI observes the keyed entity
        // from the page, while frame notifications only need to reach the roller.
        let handle = window.use_keyed_state(("game-wheel", source.id), cx, |_, cx| {
            cx.new(|cx| Roller::new(source.clone(), cx.focus_handle().tab_stop(true)))
        });
        let state = handle.read(cx).clone();
        state.update(cx, |roller, _| {
            let old = &roller.source;
            // A case or whitespace edit cancels the pending choice without changing the
            // normalized query. Return to the committed row instead of waiting for its preview.
            let cancelled = roller.drag.is_none()
                && source.pending.is_none()
                && !roller.indices.is_empty()
                && source
                    .game
                    .as_ref()
                    .is_some_and(|game| roller.version(roller.motion.target).id != game.id);

            if cancelled
                || old.query != source.query
                || old.kind != source.kind
                || !Arc::ptr_eq(&old.directory, &source.directory)
            {
                *roller = Roller::new(source, roller.focus.clone());
            } else {
                roller.source = source;
            }
        });
        let empty = state.read(cx).empty;
        let viewport = div()
            .relative()
            .flex_1()
            .min_h_0()
            .max_h(units(cap))
            .when_else(
                empty,
                |view| view.child(self.no_results.size_full()),
                |view| view.child(state),
            );

        column()
            .flex_1()
            .min_h_0()
            .gap_0()
            .child(viewport)
            .child(self.controls)
    }
}
