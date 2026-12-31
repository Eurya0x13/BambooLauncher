// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiListPickerRow, DropdownGeometry and PressSlideGesture on the GPUI popover host.
mod content;
mod panel;
mod rows;
pub use content::icon_popover;
mod surface;

use rows::Sections;

pub(super) use surface::{action_button, clip::Clip};
pub(crate) use surface::{take_anchor_fill, take_split_anchor};

use super::*;
use super::{
    picker_drag::{Drag, Indicator},
    picker_motion::Morph,
};
use crate::design_system::tokens::{
    BUTTON_PADDING, METRIC_PICKER_MENU_WIDTH, MOTION_FADE_IN, TOOLBAR_FIELD_HEIGHT,
};
use gpui_kit::{
    Bounds, LongPressEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Point, TouchDragEvent,
    TouchPhase,
    base::{POPUP_PRIORITY, Positioner, layer_priority},
    canvas, deferred,
};
use std::cell::RefCell;

/// An exiting menu still paints the shared surface. Its chevron can already
/// turn back, but a field must not paint a second background under the join.
#[derive(Clone, Copy)]
struct TriggerState {
    open: bool,
    visible: bool,
}

impl TriggerState {
    fn expanded(self, owns_anchor: bool) -> bool {
        if owns_anchor { self.visible } else { self.open }
    }
}

type Trigger = Box<dyn FnOnce(TriggerState, f32) -> AnyElement>;

#[derive(IntoElement)]
struct Picker {
    id: ElementId,
    trigger: Trigger,
    anchor: Option<Anchor>,
    group: Option<Size<Pixels>>,
    icon: Option<IconName>,
    width: Pixels,
    fixed_ink: bool,
    title: Option<SharedString>,
    rows: usize,
    searchable: bool,
    build: Build,
}

enum Build {
    Rows(Box<dyn FnOnce(Shared, WeakEntity<PopoverState>, &mut Window, &mut App) -> PanelData>),
    Content(Box<dyn FnOnce(&App) -> Div>),
}

impl Build {
    fn render(
        self,
        state: Shared,
        popup: Handle,
        requested: Pixels,
        now: Instant,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        match self {
            Self::Rows(build) => build(state, popup, window, cx).render(requested, now, window, cx),
            Self::Content(build) => {
                content::panel(state, popup, requested, now, build(cx), window, cx)
            }
        }
    }
}

pub(super) fn actions(
    id: ElementId,
    anchor: Anchor,
    icon: Option<IconName>,
    group: Option<Size<Pixels>>,
    trigger: impl FnOnce(bool) -> AnyElement + 'static,
    title: Option<SharedString>,
    build: impl FnOnce(WeakEntity<PopoverState>, &App) -> Panel + 'static,
) -> AnyElement {
    Picker {
        id,
        trigger: Box::new(move |state, _| trigger(state.open)),
        anchor: Some(anchor),
        group,
        icon,
        width: px(0.),
        fixed_ink: true,
        title,
        rows: 0,
        searchable: false,
        build: Build::Rows(Box::new(move |state, popup, window, cx| {
            build(popup.clone(), cx).into_data(state, popup, window)
        })),
    }
    .into_any_element()
}

impl Panel {
    fn into_data(
        self,
        state: Shared,
        popup: WeakEntity<PopoverState>,
        window: &Window,
    ) -> PanelData {
        let scale = f32::from(window.rem_size()) / 16.;
        let width = if state.borrow().icon.is_some() {
            px(self.width * scale)
        } else if self.width == PANEL_WIDTH {
            let inset = if compact_window(window) {
                logical::SPACE_S1
            } else {
                0.
            };
            px((PANEL_WIDTH - inset) * scale)
        } else {
            px(self.width)
        };
        let entries = self.entries;
        PanelData {
            state,
            popup,
            width: Some(width),
            owns_anchor: false,
            fit_labels: false,
            search: None,
            count: entries.len(),
            selected: entries
                .iter()
                .position(|item| item.selected() && item.enabled()),
            icons: entries.iter().any(MenuItem::has_icon),
            sections: Sections::new(&entries),
            row: Rc::new(move |i| entries[i].clone()),
        }
    }
}

pub(crate) fn attach_picker<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: impl FnOnce(bool, f32) -> Button + 'static,
    title: SharedString,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    presentation: Presentation<T>,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let fit_labels = matches!(presentation, Presentation::FitLabels);
    let unselected = matches!(presentation, Presentation::Unselected);
    let owns_anchor = unselected || matches!(presentation, Presentation::Field(_));
    let width = match presentation {
        Presentation::Field(size) => size,
        _ => px(0.),
    };
    Picker {
        id: id.into(),
        trigger: Box::new(move |state, press| {
            let button = trigger(state.expanded(owns_anchor), press);
            if fit_labels {
                // A custom sheet face may already have claimed the anchor in its builder.
                surface::action_button(button)
            } else {
                button
            }
            .into_any_element()
        }),
        anchor: None,
        group: None,
        icon: None,
        width,
        fixed_ink: owns_anchor || fit_labels,
        title: Some(title),
        rows: options.as_ref().len(),
        searchable: matches!(presentation, Presentation::Versions(_)),
        build: Build::Rows(Box::new(move |state, popup, window, cx| {
            let choose = Rc::new(choose);
            let items = options.as_ref();
            let mut search = None;
            let mut matching = None;
            let mut mark = None;
            let mut counts = None;
            match presentation {
                Presentation::Plain
                | Presentation::FitLabels
                | Presentation::Unselected
                | Presentation::Field(_) => {}
                Presentation::Icons(icon) => mark = Some(icon),
                Presentation::Counts(tally) => counts = Some(tally),
                Presentation::Versions(version) => {
                    let session = state.clone();
                    let select = choose.clone();
                    let versions = Versions::new(
                        items,
                        version,
                        popup.clone(),
                        move |value, window, cx| {
                            if session.borrow().closing.is_none() {
                                session.borrow_mut().close(true, cx.reduce_motion());
                                select(value, window, cx);
                                window.refresh();
                            }
                        },
                        window,
                        cx,
                    );
                    search = Some(versions.input);
                    matching = versions.matching;
                }
            }
            let count = matching.as_ref().map_or(items.len(), Vec::len);
            let index = move |i: usize| matching.as_ref().map_or(i, |v| v[i]);
            let selected = (0..count).position(|i| !unselected && items[index(i)].value == current);
            let icons = mark.is_some_and(|icon| items.iter().any(|item| icon(item).is_some()));
            let options = Rc::new(options);
            PanelData {
                state,
                popup,
                width: None,
                owns_anchor,
                fit_labels,
                search,
                count,
                selected,
                icons,
                sections: Sections::default(),
                row: Rc::new(move |i| {
                    let n = index(i);
                    let item = &options.as_ref().as_ref()[n];
                    let kind = Kind::Value {
                        selected: selected == Some(i),
                        mark: mark.and_then(|icon| icon(item)),
                        count: counts.as_ref().and_then(|v| v.get(n).copied()),
                    };
                    let choose = choose.clone();
                    let options = options.clone();
                    MenuItem::new(
                        ("picker-option", i),
                        item.text(),
                        kind,
                        move |window, cx| {
                            choose(&options.as_ref().as_ref()[n].value, window, cx);
                        },
                    )
                }),
            }
        })),
    }
    .into_any_element()
}

#[derive(Default)]
struct Session {
    morph: Morph,
    custom: bool,
    measured_height: Option<Pixels>,
    drag: Drag,
    wheel: crate::design_system::ClampedWheel,
    indicator: Indicator,
    closing: Option<Instant>,
    popup: Option<WeakEntity<PopoverState>>,
    anchor: Bounds<Pixels>,
    group: Option<Size<Pixels>>,
    action_anchor: bool,
    icon: Option<IconName>,
    anchor_fill: Option<Hsla>,
    split_face: Option<(crate::design_system::ButtonFace, Pixels)>,
    label_span: Option<f32>,
    target: Option<Point<Pixels>>,
    from_button: bool,
    close_on_tap: bool,
    pointer: Option<Point<Pixels>>,
    drag_bounds: Bounds<Pixels>,
    early_release: Option<Point<Pixels>>,
    open_on_hold: bool,
}

type Shared = Rc<RefCell<Session>>;

/// Context menus have a cursor origin instead of a button. The same menu
/// session keeps painting the retiring rows after their host releases focus.
#[derive(Clone, Default)]
pub(super) struct PointerSession(Shared);

impl PointerSession {
    pub(super) fn show(&mut self, at: Point<Pixels>, held: bool, reduced: bool) {
        let mut session = Session::default();
        session.anchor.origin = at;
        session.morph.begin_overlay();
        session.open(Instant::now(), reduced);
        if held {
            session.begin(at, true);
        }
        self.0 = Rc::new(RefCell::new(session));
    }

    pub(super) fn retiring(&self) -> bool {
        self.0.borrow().closing.is_some()
    }

    pub(super) fn priority(&self) -> usize {
        paint_priority(&self.0)
    }

    pub(super) fn render(
        &self,
        panel: Panel,
        popup: WeakEntity<PopoverState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let data = panel.into_data(self.0.clone(), popup, window);
        let body = data.render(px(0.), Instant::now(), window, cx);
        if self.0.borrow().ready_to_dismiss() {
            self.0.borrow_mut().reset();
            return div();
        }
        let state = self.0.clone();
        body.child(
            canvas(
                move |bounds, _, _| state.borrow_mut().target = Some(bounds.origin),
                |_, _, _, _| (),
            )
            .absolute()
            .inset_0(),
        )
    }
}

// Match Popup's dialog layer for the separately deferred surface, trigger and exit.
// A fresh popover's background, trigger and list must all cover a retiring one.
fn paint_priority(state: &Shared) -> usize {
    let priority = layer_priority(POPUP_PRIORITY);
    if state.borrow().closing.is_some() {
        priority - 2
    } else {
        priority
    }
}

impl Session {
    // Pointer capture always stays on the original cell, even when the menu is
    // constrained by the larger surface to which the cell belongs.
    fn placement_bounds(&self) -> Bounds<Pixels> {
        let Some(size) = self.group.filter(|_| !self.anchor.is_empty()) else {
            return self.anchor;
        };
        let origin = gpui_kit::point(
            self.anchor.right() - size.width,
            self.anchor.bottom() - size.height,
        );
        Bounds::new(origin, size)
    }

    fn begin(&mut self, p: Point<Pixels>, from_button: bool) {
        if self.closing.is_some() {
            return;
        }
        self.early_release = None;
        self.wheel.reset();
        self.pointer = Some(p);
        self.from_button = from_button;
        self.close_on_tap = false;
        self.drag.begin(p.x.into(), p.y.into());
    }

    fn press_anchor(&mut self, p: Point<Pixels>, already_open: bool, reduced: bool) {
        let now = Instant::now();
        self.open(now, reduced);
        self.begin(p, true);
        self.close_on_tap = already_open;
        self.morph.set_pressed(now, true, reduced);
    }

    fn menu_hit(&self, p: Point<Pixels>) -> bool {
        self.anchor.contains(&p)
            && self
                .split_face
                .is_none_or(|(_, width)| p.x >= self.anchor.right() - width)
    }

    // A new down can still reach the previous frame's capture listener. Only
    // consume the original dismissal, or a press that reverses our own trigger.
    fn outside_press(&mut self, p: Point<Pixels>, button: MouseButton, reduced: bool) -> bool {
        if button == MouseButton::Left && self.anchor.contains(&p) {
            // The menu captures a second press only on the arrow side.
            // Dismiss it without swallowing a fresh primary click.
            if !self.menu_hit(p) {
                if self.closing.is_none() {
                    self.close(false, reduced);
                }
                return false;
            }
            self.press_anchor(p, self.closing.is_none(), reduced);
        } else if self.closing.is_some() {
            return false;
        } else {
            self.close(false, reduced);
        }
        true
    }

    fn open(&mut self, now: Instant, reduced: bool) {
        if self.closing.take().is_some() {
            self.popup = None;
        }
        self.morph.set_closing(now, false, reduced);
    }

    fn close(&mut self, selected: bool, reduced: bool) {
        self.open_on_hold = false;
        self.early_release = None;
        self.pointer = None;
        self.drag.cancel();
        let now = Instant::now();
        self.morph.set_pressed(now, false, reduced);
        let deadline = if selected && !reduced {
            now + MOTION_FADE_IN
        } else {
            self.morph.set_closing(now, true, reduced);
            now
        };
        self.closing = Some(deadline);
    }

    fn ready_to_dismiss(&self) -> bool {
        self.closing.is_some() && self.morph.is_closed()
    }

    fn reset(&mut self) {
        *self = Self {
            anchor: self.anchor,
            ..Default::default()
        };
    }
}

fn anchor_sensor(state: Shared, open: bool) -> impl IntoElement {
    let placement = state.clone();
    canvas(
        move |bounds, window, _| {
            let mut session = placement.borrow_mut();
            if open && session.group.is_some() && session.anchor != bounds {
                window.request_animation_frame();
            }
            session.anchor = bounds;
            window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal)
        },
        move |_, hit, window, _| {
            // GPUI synthesizes mouse-down only after a tap ends. Leave the
            // pending touch alone so a quick pan can still scroll the page.
            let held = state.clone();
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if open || !phase.bubble() || window.default_prevented() {
                    return;
                }
                let mut s = held.borrow_mut();
                if e.phase == TouchPhase::Started {
                    if s.custom || !hit.is_hovered(window) || !s.menu_hit(e.start_position) {
                        return;
                    }
                    s.morph.begin_overlay();
                    s.press_anchor(e.start_position, false, cx.reduce_motion());
                    s.open_on_hold = true;
                    #[cfg(target_os = "android")]
                    bamboo_design::android::long_press_feedback(cx);
                } else if s.open_on_hold {
                    // A quick release can beat the panel's first paint.
                    match e.phase {
                        TouchPhase::Ended => s.early_release = Some(e.position),
                        TouchPhase::Cancelled => s.reset(),
                        _ => {}
                    }
                } else {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                window.refresh();
            });
            // A short tap can finish before the first panel sensor is painted.
            // Once the panel is live, let it resolve the final drag position.
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if !phase.capture() || e.button != MouseButton::Left {
                    return;
                }
                let mut s = state.borrow_mut();
                if !s.from_button || s.pointer.is_none() {
                    return;
                }
                s.morph
                    .set_pressed(Instant::now(), false, cx.reduce_motion());
                if s.custom {
                    s.pointer = None;
                    s.drag.cancel();
                } else if !open && s.icon.is_some() {
                    // The overlay may not have registered its sensor yet.
                    s.early_release = Some(e.position);
                } else if !open {
                    s.pointer = None;
                    s.drag.cancel();
                }
                window.refresh();
            });
        },
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for Picker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = (self.id.clone(), "picker-session");
        let shared: Shared = window
            .use_keyed_state(key, cx, |_, _| Shared::default())
            .read(cx)
            .clone();
        let cover = self.icon.is_some();
        let scale = f32::from(window.rem_size()) / 16.;
        let grouped = self.group.is_some();
        {
            let mut state = shared.borrow_mut();
            state.icon = self.icon;
            state.group = self.group.map(|size| {
                // The right edge is fixed. Round the width inward so a fractional
                // column never lends an extra pixel to the left of the menu.
                let density = window.scale_factor();
                gpui_kit::size(
                    (size.width * scale * density).floor() / density,
                    (size.height * scale * density).round() / density,
                )
            });
            state.custom = matches!(self.build, Build::Content(_));
            if cover {
                state.morph.cover_anchor();
            }
        }
        let placement = shared.clone();
        let toggle = shared.clone();
        let anchor = shared.clone();
        let anchor_bounds = shared.borrow().anchor;
        let placement_bounds = shared.borrow().placement_bounds();
        let now = Instant::now();
        let trigger = self.trigger;
        let origin = match self.anchor {
            Some(Anchor::TopRight)
                if placement_bounds.center().y > window.viewport_size().height * 0.5 =>
            {
                Anchor::BottomRight
            }
            Some(anchor) => anchor,
            None if Layout::new(window, anchor_bounds, self.rows, self.searchable, 0, false).up => {
                Anchor::BottomRight
            }
            None => Anchor::TopRight,
        };
        let held = std::mem::take(&mut shared.borrow_mut().open_on_hold);
        let host = Popover::new(self.id)
            .when(held, |host| host.open(true))
            .anchor(origin)
            .offset(if cover {
                -anchor_bounds.size.height
            } else if grouped && matches!(origin, Anchor::BottomRight) {
                SPACE_S2 * scale + anchor_bounds.top() - placement_bounds.top()
            } else {
                SPACE_S2 * scale
            })
            .overlay_closable(false)
            .on_position(move |position, _| {
                placement.borrow_mut().target = Some(position.bounds.origin);
            })
            .on_open_change(move |open, window, cx| {
                let mut s = toggle.borrow_mut();
                if *open {
                    if s.closing.is_none() {
                        s.morph.begin_overlay();
                    }
                    if window.last_input_was_keyboard() {
                        s.open(Instant::now(), cx.reduce_motion());
                    } else {
                        s.press_anchor(window.mouse_position(), false, cx.reduce_motion());
                    }
                } else if s.closing.is_none() {
                    s.close(false, cx.reduce_motion());
                    window.refresh();
                }
            });

        // Both Popover and Popup occlude the original rectangle. Close the host
        // immediately, then paint the remaining motion without a live popup.
        let mut exit = None;
        let retiring = shared.borrow().closing.is_some();
        let host = if retiring {
            let placement = {
                let s = shared.borrow();
                s.popup.clone().zip(s.target)
            };
            if let Some((popup, target)) = placement {
                let panel = self
                    .build
                    .render(shared.clone(), popup, self.width, now, window, cx);
                if !shared.borrow().ready_to_dismiss() {
                    let position = Positioner::corner(Anchor::TopLeft, target).child(panel);
                    exit = Some(deferred(position).with_priority(paint_priority(&shared)));
                }
            }
            if exit.is_none() {
                shared.borrow_mut().reset();
            }
            host.open(false)
        } else {
            host.content(move |_, window, cx| {
                self.build
                    .render(shared, cx.weak_entity(), self.width, now, window, cx)
                    .id("picker-panel")
                    .when_some(self.title, |body, title| body.aria_label(title))
            })
        };
        host.trigger_with(move |open, _, cx| {
            let visible = open || exit.is_some();
            let state = TriggerState { open, visible };
            if cover {
                // Keep the button in the focus chain. The overlay draws both the
                // moving glyph and its surface until the last frame of dismissal.
                return div()
                    .relative()
                    .child(
                        div()
                            .when(visible, |slot| slot.opacity(0.))
                            .child(trigger(state, 1.)),
                    )
                    .child(anchor_sensor(anchor, open))
                    .children(exit)
                    .into_any_element();
            }
            if grouped {
                return div()
                    .relative()
                    .w_full()
                    .child(trigger(state, 1.))
                    .child(anchor_sensor(anchor, open))
                    .children(exit)
                    .into_any_element();
            }
            if self.anchor.is_some() {
                // The fused surface includes the trigger. Keep its ink above the
                // join and its measured slot in the toolbar throughout dismissal.
                let face = surface::trigger(|_| trigger(state, 1.), visible, &anchor);
                let face = if visible {
                    deferred(face)
                        .with_priority(paint_priority(&anchor))
                        .into_any_element()
                } else {
                    face
                };
                return div()
                    .relative()
                    .when(visible && !anchor_bounds.is_empty(), |slot| {
                        slot.w(anchor_bounds.size.width)
                            .h(anchor_bounds.size.height)
                    })
                    .child(face)
                    .child(anchor_sensor(anchor, open))
                    .children(exit)
                    .into_any_element();
            }
            let press = anchor.borrow().morph.press_scale(now, cx.reduce_motion());
            // Field ink is painted from the fixed anchor in one coordinate space.
            // Its spring must never feed back into flex sizing or text measurement.
            let zoom = if self.fixed_ink { 1. } else { press };
            let height = anchor_bounds.size.height;
            let enlarged = zoom != 1. && height > px(0.);
            // As in MochiDropdown.graphicsLayer, the measured slot stays
            // fixed. Draw beyond it symmetrically without flex shrinking the face.
            let face = div()
                .w_full()
                .when(enlarged, |face| {
                    let inset = gpui_kit::relative((1. - zoom) * 0.5);
                    face.absolute()
                        .left(inset)
                        .top(inset)
                        .w(gpui_kit::relative(zoom))
                        .h(gpui_kit::relative(zoom))
                })
                .child(surface::trigger(
                    |_| trigger(state, press),
                    visible,
                    &anchor,
                ));
            // The host queues the popup after its trigger. Keep the original
            // face and its focus handle, above the shared surface and below
            // the list, in the same order as DropdownOverlay.
            let face = if visible {
                deferred(face)
                    .with_priority(paint_priority(&anchor))
                    .into_any_element()
            } else {
                face.into_any_element()
            };
            div()
                .relative()
                .w_full()
                // A deferred, absolutely scaled face contributes no intrinsic width.
                // Preserve both axes so neighboring toolbar buttons never shift.
                .when(enlarged, |slot| slot.w(anchor_bounds.size.width).h(height))
                .child(crate::design_system::scaled_panel(face, zoom))
                .child(anchor_sensor(anchor, open))
                .children(exit)
                .into_any_element()
        })
    }
}

#[derive(Clone)]
struct PanelData {
    state: Shared,
    popup: WeakEntity<PopoverState>,
    owns_anchor: bool,
    fit_labels: bool,
    icons: bool,
    width: Option<Pixels>,
    sections: Sections,
    row: Rc<dyn Fn(usize) -> MenuItem>,
    search: Option<Entity<InputState>>,
    count: usize,
    selected: Option<usize>,
}

#[derive(Clone)]
struct List {
    scroll: UniformListScrollHandle,
    sections: Sections,
    gap: f32,
    count: usize,
    row: f32,
    scale: f32,
}

impl List {
    // GPUI keeps a pixel offset. During the opening spring both the viewport and
    // the snapped rows grow, so keep the same position in the scrollable range.
    fn rescale_scroll(&self, previous: f32, extent: f32) {
        if previous <= 0. || previous == extent {
            return;
        }
        let handle = self.scroll.0.borrow();
        let mut offset = handle.base_handle.offset();
        // During the first few frames the whole scroll range can be just a few
        // pixels. Use the list's actual snapped bounds to avoid magnifying rounding.
        let measured = handle.base_handle.max_offset().y;
        let range = if measured > px(0.) {
            f32::from(measured)
        } else {
            previous
        };
        let distance = -f32::from(offset.y);
        let fraction = if distance > 0. && range - distance < 1. {
            1.
        } else {
            (distance / range).clamp(0., 1.)
        };
        offset.y = px(-fraction * extent);
        handle.base_handle.set_offset(offset);
    }

    fn hit(&self, bounds: Bounds<Pixels>, p: Point<Pixels>, offset: Pixels) -> Option<usize> {
        if !bounds.contains(&p) {
            return None;
        }
        self.sections.hit(
            (p.y - bounds.top() - offset).into(),
            self.count,
            self.row,
            self.gap,
        )
    }

    fn extent(&self) -> f32 {
        self.count as f32 * self.row + self.sections.gaps() as f32 * self.gap
    }

    fn top(&self, position: f32) -> f32 {
        self.sections.top(position, self.count, self.row, self.gap)
    }

    fn reveal(&self, index: usize, strategy: ScrollStrategy) {
        if self.sections.gaps() == 0 {
            self.scroll.scroll_to_item(index, strategy);
        } else {
            self.scroll.0.borrow().base_handle.scroll_to_item(index);
        }
    }

    fn track(
        &self,
        state: &mut Session,
        bounds: Bounds<Pixels>,
        p: Point<Pixels>,
        window: &Window,
    ) {
        if state.pointer.is_none() {
            return;
        }
        state.pointer = Some(p);
        state.drag_bounds = bounds;
        let offset = window.pixel_snap(self.scroll.0.borrow().base_handle.offset().y);
        state
            .drag
            .track(p, self.hit(bounds, p, offset), self.scale, window);
    }

    fn advance(&self, state: &mut Session, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some(at) = state.pointer else { return };
        let scroll = self.scroll.0.borrow().base_handle.clone();
        if state
            .drag
            .scroll_edge(at, bounds, self.extent(), self.row, &scroll, window)
        {
            self.track(state, bounds, at, window);
        }
    }
}

struct Layout {
    available: f32,
    scale: f32,
    row: f32,
    pad: f32,
    header: f32,
    max_width: f32,
    height: f32,
    overflow: bool,
    up: bool,
}

fn open_above(above: f32, below: f32, natural: f32) -> bool {
    below < natural && above > below
}

impl Layout {
    fn new(
        window: &Window,
        anchor: Bounds<Pixels>,
        count: usize,
        searchable: bool,
        gaps: usize,
        cover: bool,
    ) -> Self {
        let scale = f32::from(window.rem_size()) / 16.;
        let row = row_height(window);
        let pad = f32::from(SPACE_S2) * scale;
        let margin = f32::from(SPACE_S3) * scale;
        let header = if searchable {
            f32::from(BUTTON_MEDIUM) * scale + pad
        } else {
            0.
        };
        let safe = crate::safe_area::safe_insets(window).0;
        #[cfg(target_os = "android")]
        let keyboard = bamboo_design::android_insets::ime_inset(window);
        #[cfg(not(target_os = "android"))]
        let keyboard = px(0.);
        let view = window.viewport_size();
        let gap = if cover {
            -f32::from(anchor.size.height)
        } else {
            pad
        };
        let above = f32::from(anchor.top() - safe.top) - margin - gap;
        let below =
            f32::from(view.height - safe.bottom.max(keyboard) - anchor.bottom()) - margin - gap;
        let natural = header
            + 2. * pad
            + row * count.max(1) as f32
            + gaps as f32 * rows::divider_height(scale);
        let available = if anchor.is_empty() {
            f32::from(view.height - safe.top - safe.bottom.max(keyboard)) - 2. * margin
        } else {
            above.max(below)
        }
        .max(header + 2. * pad + row);
        let height = natural.min(available);
        Self {
            scale,
            row,
            pad,
            header,
            available,
            max_width: (f32::from(view.width - safe.left - safe.right) - 2. * margin).max(1.),
            height,
            overflow: natural > height + 0.5,
            up: open_above(above, below, natural),
        }
    }
}

impl PanelData {
    fn commit(&self, index: usize, window: &mut Window, cx: &mut App) {
        if index >= self.count || self.state.borrow().closing.is_some() {
            return;
        }
        let item = (self.row)(index);
        if !item.enabled() {
            return;
        }
        self.state
            .borrow_mut()
            .close(item.is_value(), cx.reduce_motion());
        (item.run)(window, cx);
        window.refresh();
    }

    fn end(&self, window: &mut Window, cx: &mut App) {
        let mut state = self.state.borrow_mut();
        state.pointer = None;
        state
            .morph
            .set_pressed(Instant::now(), false, cx.reduce_motion());
        let released = state.drag.release();
        if released.is_some() || state.from_button {
            window.prevent_default();
            cx.stop_propagation();
        }
        match released {
            Some(Some(index)) => {
                drop(state);
                self.commit(index, window, cx);
                cx.stop_propagation();
            }
            Some(None) if state.from_button => state.close(false, cx.reduce_motion()),
            None if state.close_on_tap => state.close(false, cx.reduce_motion()),
            _ => {}
        }
        window.refresh();
    }

    fn sensor(&self, list: List, target: Option<Bounds<Pixels>>) -> impl IntoElement {
        let panel = self.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal),
            move |bounds, hit, window, _| {
                list.listen_wheel(panel.state.clone(), hit.clone(), window);
                let bounds = target.unwrap_or(bounds);
                let early = panel.state.borrow_mut().early_release.take();
                if let Some(at) = early {
                    let release = panel.clone();
                    let hit = list.clone();
                    window.on_next_frame(move |window, cx| {
                        let mut s = release.state.borrow_mut();
                        if s.from_button && s.pointer.is_some() {
                            hit.track(&mut s, bounds, at, window);
                            drop(s);
                            release.end(window, cx);
                        }
                    });
                }
                panel.state.borrow_mut().drag_bounds = bounds;
                list.advance(&mut panel.state.borrow_mut(), bounds, window);
                let moving = panel.clone();
                let mouse = list.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
                    if phase.capture()
                        && e.pressed_button == Some(MouseButton::Left)
                        && moving.state.borrow().pointer.is_some()
                    {
                        mouse.track(&mut moving.state.borrow_mut(), bounds, e.position, window);
                        window.refresh();
                    }
                });
                let up = panel.clone();
                let release = list.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase.capture()
                        && e.button == MouseButton::Left
                        && up.state.borrow().pointer.is_some()
                    {
                        release.track(&mut up.state.borrow_mut(), bounds, e.position, window);
                        up.end(window, cx);
                    }
                });
                let exit = panel.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                    if phase.capture() && exit.state.borrow().pointer.is_some() {
                        exit.state.borrow_mut().close(false, cx.reduce_motion());
                        window.refresh();
                    }
                });
                let held = panel.clone();
                let held_list = list.clone();
                window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                    if !phase.capture() {
                        return;
                    }
                    let mut s = held.state.borrow_mut();
                    if !s.from_button || s.pointer.is_none() {
                        return;
                    }
                    match e.phase {
                        TouchPhase::Started => return,
                        TouchPhase::Cancelled => s.close(false, cx.reduce_motion()),
                        TouchPhase::Moved => held_list.track(&mut s, bounds, e.position, window),
                        TouchPhase::Ended => {
                            held_list.track(&mut s, bounds, e.position, window);
                            drop(s);
                            held.end(window, cx);
                        }
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    window.refresh();
                });
                window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                    if !phase.capture() {
                        return;
                    }
                    let mut s = panel.state.borrow_mut();
                    if s.closing.is_some() {
                        return;
                    }
                    let row_at = |p, window: &Window| {
                        let offset = list.scroll.0.borrow().base_handle.offset().y;
                        list.hit(bounds, p, window.pixel_snap(offset))
                    };
                    if e.phase == TouchPhase::Started {
                        if !hit.is_hovered(window) || !bounds.contains(&e.start_position) {
                            return;
                        }
                        s.wheel.reset();
                        // A long list needs native scrolling. Sliding from its
                        // trigger is handled by the long-press stream above.
                        if list.extent() > f32::from(bounds.size.height) + 0.5 {
                            return;
                        }
                        s.begin(e.start_position, false);
                        s.drag.press_row(row_at(e.start_position, window));
                    } else if s.pointer.is_none() || s.from_button {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    match e.phase {
                        TouchPhase::Started => {}
                        TouchPhase::Moved => list.track(&mut s, bounds, e.position, window),
                        TouchPhase::Cancelled => s.close(false, cx.reduce_motion()),
                        TouchPhase::Ended => {
                            list.track(&mut s, bounds, e.position, window);
                            let tap = !s.drag.dragging();
                            let row = row_at(e.position, window);
                            drop(s);
                            panel.end(window, cx);
                            if tap
                                && let Some(index) = row
                                && row_at(e.start_position, window) == Some(index)
                            {
                                panel.commit(index, window, cx);
                            }
                            return;
                        }
                    }
                    window.refresh();
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn entry(&self, index: usize) -> MenuItem {
        let mut item = (self.row)(index);
        let panel = self.clone();
        item.run = Rc::new(move |window, cx| panel.commit(index, window, cx));
        item
    }

    fn render(self, requested: Pixels, now: Instant, window: &mut Window, cx: &mut App) -> Div {
        let mut s = self.state.borrow_mut();
        let retiring = s.closing.is_some();
        let first = s.popup.is_none();
        if first {
            s.popup = Some(self.popup.clone());
        }
        let anchor = s.placement_bounds();
        let Layout {
            scale,
            row,
            pad,
            header,
            max_width,
            height,
            overflow,
            up,
            ..
        } = Layout::new(
            window,
            anchor,
            self.count,
            self.search.is_some(),
            self.sections.gaps(),
            s.icon.is_some(),
        );
        // Measure once per opening, outside the animated row transform. The
        // shared inset, row padding and check must fit even after selection.
        let fitted = if self.fit_labels {
            let span = s.label_span.get_or_insert_with(|| {
                let mut style = window.text_style();
                style.font_weight = FontWeight::NORMAL;
                let labels = (0..self.count).map(|i| (self.row)(i).label);
                let longest = labels
                    .map(|label| {
                        crate::staging::line_width(
                            &label,
                            TEXT_MENU_ITEM.size * scale,
                            &style,
                            window,
                        )
                    })
                    .fold(0., f32::max);
                (longest / scale).ceil() + f32::from(choice_padding())
            });
            *span * scale
        } else {
            0.
        };
        let width = self
            .width
            .map(f32::from)
            .unwrap_or_else(|| {
                f32::from(requested.max(anchor.size.width))
                    .max(f32::from(METRIC_PICKER_MENU_WIDTH) * scale)
                    .max(fitted)
            })
            .min(max_width)
            .min(s.group.map_or(max_width, |size| f32::from(size.width)));
        let reduced = cx.reduce_motion();
        let view = s.panel_frame([width, height], up, now, reduced, window);
        let frame = &view.frame;
        let target = view.target;
        if frame.done {
            return div();
        }
        let icon = s.icon.clone();
        let highlight = s.drag.highlight(now, reduced);
        let contact_style = (s.drag.opacity(), s.drag.press());
        let contact = s.pointer;
        let (center, following) = s.drag.follow(now, contact, reduced);
        let drag_pointer = center.map(|p| (p, s.drag_bounds));
        let indicator = s.indicator.position(self.selected, now, reduced);
        if indicator.is_some_and(|b| b.1)
            || following
            || frame.active
            || retiring
            || highlight.is_some_and(|b| b.2)
        {
            window.request_animation_frame();
        }
        drop(s);
        let count = self.count;
        let zoom = frame.content_scale.max(0.01);
        // The list, pointer, scroll edges and highlights must use the same snapped stride.
        let resting_row = row;
        let row = f32::from(window.pixel_snap(px(row * zoom))).max(1. / window.scale_factor());
        let viewport = (height - 2. * pad - header) * zoom;
        let gap = rows::divider_height(scale * zoom);
        let extent = (count as f32 * row + self.sections.gaps() as f32 * gap - viewport).max(0.);
        let query = self.search.as_ref().map(|q| q.read(cx).value());
        let key = ("picker-list", self.popup.entity_id());
        let store = window.use_keyed_state(key, cx, |_, _| {
            (
                UniformListScrollHandle::new(),
                Rc::new(Vec::<gpui_kit::FocusHandle>::new()),
                None::<SharedString>,
                0_f32,
            )
        });
        let (list, handles) = store.update(cx, |(scroll, keys, prev, last_extent), cx| {
            let list = List {
                scroll: scroll.clone(),
                sections: self.sections.clone(),
                gap,
                count,
                row,
                scale,
            };
            let changed = first || keys.len() != count || *prev != query;
            if changed || retiring || reduced || !overflow {
                self.state.borrow_mut().wheel.reset();
            }
            if !retiring && changed {
                Rc::make_mut(keys).resize_with(count, || cx.focus_handle().tab_stop(true));
                if count > 0 {
                    let filtered = query.as_ref().is_some_and(|q| !q.is_empty());
                    let i = self
                        .selected
                        .filter(|_| !filtered)
                        .or_else(|| (0..count).find(|&i| self.sections.enabled(i)));
                    if let Some(i) = i {
                        list.reveal(
                            i,
                            if filtered {
                                ScrollStrategy::Top
                            } else {
                                ScrollStrategy::Center
                            },
                        );
                    }
                    if first
                        && self.search.is_none()
                        && let Some(i) = i
                    {
                        let handle = keys[i].clone();
                        let popup = self.popup.clone();
                        let state = self.state.clone();
                        window.on_next_frame(move |window, cx| {
                            if state.borrow().closing.is_none()
                                && let Some(popup) = popup.upgrade()
                                && popup.read(cx).is_open()
                                && popup.read(cx).focus_handle(cx).is_focused(window)
                            {
                                handle.focus(window, cx);
                            }
                        });
                    }
                }
                *prev = query;
            } else {
                list.rescale_scroll(*last_extent, extent);
            }
            *last_extent = extent;
            (list, keys.clone())
        });
        let scroll = list.scroll.clone();
        self.state
            .borrow_mut()
            .wheel
            .advance(&scroll.0.borrow().base_handle, now, window);
        let clip = Clip::new(frame, scale, &self.state);
        let feedback = Highlight {
            tracking: highlight.is_some() || self.state.borrow().drag.dragging(),
            icons: self.icons,
            sliding: indicator.is_some_and(|(_, moving)| moving),
            clip: clip.clone(),
        };
        let panel = self.clone();
        let keys = handles.clone();
        let c = palette(cx);
        let render_row = move |i: usize, window: &Window, cx: &App| {
            let item = panel.entry(i);
            if retiring {
                return item.passive(px(row), feedback.clone(), window, cx);
            }
            let focused = window.last_input_was_keyboard() && keys[i].is_focused(window);
            let button = item
                .button(px(row), focused, feedback.clone(), window, cx)
                .track_focus(&keys[i]);
            div().h(px(row)).child(button)
        };
        let body = list.render(render_row, retiring, window, cx);
        let pressed = self.state.clone();
        let mut items = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden();
        let offset = window.pixel_snap(scroll.0.borrow().base_handle.offset().y);
        if let Some((start, end, _)) = highlight {
            items = items.child(item::drag_band(
                (
                    offset + px(list.top(start)),
                    offset + px(list.top(end - 1.) + row),
                ),
                drag_pointer,
                contact_style,
                scale * zoom,
                row,
                clip.as_ref(),
                cx,
            ));
        }
        // At rest the row draws its own selection, so deferred scrolling and a newly
        // filtered result never use the previous frame's scroll offset.
        if let Some((position, true)) = indicator {
            items = items.child(item::selection_band(
                offset + px(list.top(position)),
                row,
                scale * zoom,
                clip.as_ref(),
                cx,
            ));
        }
        if count == 0 {
            items = items.child(
                crate::row()
                    .h(px(row))
                    .justify_center()
                    .text_color(c.text_muted)
                    .child(TEXT_BODY.label(div(), tr!("没有匹配的内容。"))),
            );
        } else if retiring {
            items = items.child(body);
        } else {
            // Icon menus resolve a press-slide against the final list, including
            // during the opening spring. The animation only moves the artwork.
            let mut hit = list.clone();
            let bounds = icon.as_ref().map(|_| {
                hit.row = resting_row;
                hit.gap = rows::divider_height(scale);
                Bounds::new(
                    target + gpui_kit::point(px(pad), px(pad + header)),
                    gpui_kit::size(px(width - 2. * pad), px(height - 2. * pad - header)),
                )
            });
            items = items
                .child(body)
                .child(self.sensor(hit.clone(), bounds))
                .on_mouse_down(MouseButton::Left, move |e, window, _| {
                    if !overflow || !window.last_input_was_touch() {
                        let mut state = pressed.borrow_mut();
                        state.begin(e.position, false);
                        let offset = hit.scroll.0.borrow().base_handle.offset().y;
                        let row = hit.hit(state.drag_bounds, e.position, window.pixel_snap(offset));
                        state.drag.press_row(row);
                        window.refresh();
                    }
                });
        }
        let search_focus = self.search.as_ref().map(|input| input.focus_handle(cx));
        let inner_w = (width - 2. * pad) * zoom;
        let inner_h = (height - 2. * pad) * zoom;
        let contents = column()
            .absolute()
            .left(px((frame.width - inner_w) * 0.5))
            .top(px((frame.height - inner_h) * 0.5))
            .w(px(inner_w))
            .h(px(inner_h))
            .gap_0()
            .opacity(frame.content)
            .children(self.search.map(|input| {
                let field = div().flex_none().h(px(header * zoom));
                if retiring {
                    field.child(passive_search(input.read(cx).value(), cx))
                } else {
                    field.child(search_field(
                        "version-query",
                        tr!("搜索版本号"),
                        &input,
                        false,
                    ))
                }
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(items.h_full())
                    .when(overflow && !retiring, |body| {
                        body.child(menu_scrollbar(&scroll, c.text_muted))
                    }),
            );
        let keyboard = self.state.clone();
        let selected = self.selected;
        let root = view.wrap(self.state, self.owns_anchor, contents, cx);
        if retiring {
            return root;
        }
        root.on_key_down(move |e, window, cx| {
            if keyboard.borrow().closing.is_some() {
                return;
            }
            let key = e.keystroke.key.as_str();
            let index = handles.iter().position(|h| h.is_focused(window));
            if let Some(input) = &search_focus
                && !input.is_focused(window)
                && (key == "/" || (key == "up" && index == Some(0)))
            {
                input.focus(window, cx);
                cx.stop_propagation();
                return;
            }
            if count == 0 {
                return;
            }
            let Some(next) = list.sections.next(count, index, selected, key) else {
                return;
            };
            keyboard.borrow_mut().wheel.reset();
            list.reveal(next, ScrollStrategy::Nearest);
            handles[next].focus(window, cx);
            cx.stop_propagation();
        })
    }
}

// Keep the query visible during the exit without leaving an editable IME target.
fn passive_search(query: SharedString, cx: &App) -> Div {
    let c = palette(cx);
    let (text, ink) = if query.is_empty() {
        (SharedString::from(tr!("搜索版本号")), c.text_muted)
    } else {
        (query, c.text)
    };
    row()
        .w_full()
        .h(ui_length(TOOLBAR_FIELD_HEIGHT))
        .px(ui_length(BUTTON_PADDING))
        .gap(ui_length(SPACE_S2))
        .bg(c.search_surface())
        .g2(Curve::Control)
        .text_color(c.text_muted)
        .child(crate::design_system::control_glyph(
            IconName::Search,
            ICON_INLINE,
        ))
        .child(
            TEXT_ACTION
                .label(div().flex_1().min_w_0().truncate(), text)
                .text_color(ink),
        )
}

#[cfg(test)]
mod tests {
    use super::{List, POPUP_PRIORITY, Session, Shared, logical, open_above, paint_priority};
    use gpui_kit::{Bounds, MouseButton, UniformListScrollHandle, point, px, size};
    use std::time::Instant;

    #[test]
    fn grouped_menu_uses_card_edges_without_expanding_the_button_hitbox() {
        for scale in [0.88, 1., 1.5] {
            let width = px(186. * scale);
            let height = px(logical::METRIC_SHORTCUT_ROW * scale);
            let anchor = Bounds::new(point(px(160.), px(220.)), size(width / 3., height));
            let mut session = Session {
                anchor,
                ..Session::default()
            };
            assert_eq!(session.placement_bounds(), anchor);
            session.group = Some(size(width, height * 2.));
            let card = session.placement_bounds();
            assert!((card.right() - anchor.right()).abs() < px(0.01));
            assert!((card.top() - (anchor.top() - height)).abs() < px(0.01));
            assert_eq!(session.anchor, anchor);
            assert!(!session.anchor.contains(&card.center()));
        }
    }

    #[test]
    fn drag_uses_the_scrolled_row_boundary_at_each_density() {
        let origin = point(px(12.), px(40.));
        for row in [logical::METRIC_MENU_ITEM_HEIGHT, 48., 33.5, 21.25] {
            let list = List {
                scroll: UniformListScrollHandle::new(),
                sections: Default::default(),
                gap: 0.,
                count: 40,
                row,
                scale: 1.,
            };
            let bounds = Bounds::new(origin, size(px(200.), px(row * 2.)));
            let offset = px(-30. * row - 5.);
            let hit = |y| list.hit(bounds, point(origin.x, origin.y + px(y)), offset);
            assert_eq!(hit(-0.25), None);
            assert_eq!(hit(0.), Some(30));
            assert_eq!(hit(row - 5.25), Some(30));
            assert_eq!(hit(row - 5.), Some(31));
            assert_eq!(hit(2. * row - 0.25), Some(32));
            assert_eq!(hit(2. * row), None);
            assert_eq!(list.hit(bounds, origin, px(-40. * row)), None);
        }
    }

    #[test]
    fn outside_dismissal_consumes_only_the_first_press() {
        let mut session = Session::default();
        let elsewhere = point(px(160.), px(80.));
        session.open(Instant::now(), true);
        assert!(session.outside_press(elsewhere, MouseButton::Left, false));
        let deadline = session.closing.unwrap();
        assert!(!session.outside_press(elsewhere, MouseButton::Left, false));
        assert_eq!(session.closing, Some(deadline));
    }

    #[test]
    fn cancelled_hold_cannot_reopen_or_select_after_the_next_paint() {
        let mut session = Session::default();
        let at = point(px(11.), px(31.));
        session.press_anchor(at, false, false);
        session.open_on_hold = true;
        session.early_release = Some(at);
        session.close(false, false);
        assert!(!session.open_on_hold);
        assert!(session.pointer.is_none());
        assert!(session.early_release.is_none());
        assert_eq!(session.drag.release(), None);
    }

    #[test]
    fn selecting_releases_rows_and_other_triggers_before_the_exit_delay() {
        let state = Shared::default();
        let elsewhere = point(px(180.), px(160.));
        for reduced in [false, true] {
            let mut session = state.borrow_mut();
            session.open(Instant::now(), true);
            session.begin(elsewhere, false);
            session.close(true, reduced);
            assert_eq!(session.ready_to_dismiss(), reduced);
            assert!(!session.outside_press(elsewhere, MouseButton::Left, reduced));
            session.begin(elsewhere, false);
            assert!(session.pointer.is_none());
            drop(session);
            assert!(paint_priority(&state) < POPUP_PRIORITY - 1);
        }
    }

    #[test]
    fn open_split_menu_passes_the_primary_press_through() {
        let face = crate::design_system::ButtonFace {
            offset: point(px(6.), px(1.)),
            outset: point(px(4.), px(2.)),
            scale: 1.1,
        };
        let mut session = Session {
            anchor: Bounds::new(point(px(8.), px(8.)), size(px(120.), px(36.))),
            split_face: Some((face, px(36.))),
            ..Default::default()
        };
        assert!(!session.menu_hit(point(px(91.), px(24.))));
        assert!(session.menu_hit(point(px(92.), px(24.))));
        assert!(!session.menu_hit(point(px(100.), px(48.))));
        session.open(Instant::now(), true);
        assert!(!session.outside_press(point(px(91.), px(24.)), MouseButton::Left, false));
        assert!(session.closing.is_some());
        assert!(session.outside_press(point(px(92.), px(24.)), MouseButton::Left, false));
        assert!(session.closing.is_none());
    }

    #[test]
    fn chevron_follows_dismissal_even_while_the_sheet_still_owns_the_field() {
        for (open, visible) in [(true, true), (false, true), (true, true), (false, false)] {
            let state = super::TriggerState { open, visible };
            assert_eq!(state.expanded(false), open);
            assert_eq!(state.expanded(true), visible);
        }
    }

    #[test]
    fn same_trigger_reopens_mid_exit_and_does_not_close_on_release() {
        let mut session = Session {
            anchor: Bounds::new(point(px(8.), px(8.)), size(px(120.), px(36.))),
            ..Default::default()
        };
        let trigger = session.anchor.center();
        for selected in [false, true] {
            session.open(Instant::now(), true);
            session.close(selected, false);
            assert!(session.outside_press(trigger, MouseButton::Left, false));
            assert!(session.closing.is_none());
            assert_eq!(session.pointer, Some(trigger));
            assert!(!session.close_on_tap);
            assert!(!session.ready_to_dismiss());
        }
    }

    #[test]
    fn picker_keeps_the_last_selection_and_manual_scroll_during_zoom() {
        let list = List {
            scroll: UniformListScrollHandle::new(),
            sections: Default::default(),
            gap: 0.,
            count: 13,
            row: 33.,
            scale: 1.,
        };
        let handle = list.scroll.0.borrow().base_handle.clone();
        handle.set_offset(point(px(0.), px(-7.5)));
        list.rescale_scroll(8., 154.);
        assert_eq!(handle.offset().y, px(-154.));
        handle.set_offset(point(px(0.), px(-77.)));
        list.rescale_scroll(154., 120.);
        assert_eq!(handle.offset().y, px(-60.));
        list.rescale_scroll(120., 0.);
        assert_eq!(handle.offset().y, px(0.));
    }

    #[test]
    fn prefer_below_until_the_menu_needs_more_room() {
        assert!(open_above(247., 30., 151.));
        assert!(!open_above(247., 151., 151.));
        assert!(!open_above(40., 120., 420.));
    }
}
