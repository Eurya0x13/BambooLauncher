//! Bind the whole playfield once. A dragged control can move under the inspector
//! without losing its original pointer session or starting an unrelated action.
use super::*;
use bamboo_core::{
    editor::Rect,
    touch_controls::{TouchWidget, WidgetShape},
};
use gpui_kit::{
    Bounds, HitboxBehavior, MouseButton, PointerEvent, PointerPass, TouchPhase, canvas, fill,
    point, size,
};

impl ControlsEditor {
    fn contact(
        &mut self,
        event: &PointerEvent,
        bounds: Bounds<Pixels>,
        area: Canvas,
        window: &Window,
    ) -> bool {
        use TouchPhase::*;
        let sample = &event.event;
        let id = sample.id.0;
        let (x, y) = (
            f32::from(sample.position.x - bounds.left()),
            f32::from(sample.position.y - bounds.top()),
        );
        if self.inspector.has_dialog() || self.prompt.is_some() || self.error.is_some() {
            return false;
        }
        if sample.phase == Started {
            if event.has_expanded_target()
                || event.down_consumed()
                || event.move_consumed()
                || event
                    .button
                    .is_some_and(|button| button != MouseButton::Left)
            {
                return false;
            }
            event.consume_down();
        }
        if self.model.testing {
            match sample.phase {
                Started => self.model.test_down(id, x, y, area),
                Moved => {
                    event.consume_move();
                    self.model.test_move(id, x, y, area);
                }
                // GPUI sends a whole-stream cancellation one finger at a time.
                // The terminal count still includes the current finger.
                Cancelled if event.button.is_none() => {
                    self.model
                        .test_cancel_contact(id, window.active_touch_count());
                }
                Ended | Cancelled => self.model.test_up(id),
            }
            return true;
        }
        if sample.phase == Started {
            if self.contact.is_some() {
                self.cancel_touch();
            } else if self.model.begin_drag(x, y, area) {
                self.contact = Some(id);
            } else {
                // The empty playfield cannot scroll. A native fling here would
                // consume the next control press just to stop its momentum.
                event.consume_move();
            }
            return true;
        }
        if self.contact != Some(id) {
            return false;
        }
        match sample.phase {
            Moved => {
                if self.model.drag_to(x, y, area) {
                    event.consume_move();
                }
            }
            Ended | Cancelled => {
                if sample.phase == Ended {
                    self.model.drag_to(x, y, area);
                }
                self.model.end_drag(sample.phase == Cancelled);
                self.contact = None;
            }
            Started => {}
        }
        true
    }

    pub(super) fn board(&self, viewport: EditorViewport, cx: &Context<Self>) -> Div {
        let area = viewport.area;
        let colors = palette(cx);
        let model = self.inspector.preview(&self.model);
        let owner = cx.weak_entity();
        let guides = model.guides();
        let grid = model.grid && !model.testing;
        let plane = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hit, window, _| {
                window.on_pointer(&hit, move |event, pass, window, cx| {
                    if pass != PointerPass::Main {
                        return;
                    }
                    let _ = owner.update(cx, |view, cx| {
                        // The pointer session retains the DOWN callback across redraws.
                        if view.sync_viewport(window) != viewport
                            || view.contact(event, bounds, area, window)
                        {
                            cx.notify();
                        }
                    });
                });
                let mut line = |x: f32, y: f32, w: Pixels, h: Pixels, color| {
                    let origin = bounds.origin + point(px(x), px(y));
                    window.paint_quad(fill(Bounds::new(origin, size(w, h)), color));
                };
                let step = area.grid_step();
                if grid {
                    let ink = colors.border.opacity(0.55);
                    for i in 1..(area.width / step).ceil() as usize {
                        line(step * i as f32, 0., STROKE_DIVIDER, px(area.height), ink);
                    }
                    for i in 1..(area.height / step).ceil() as usize {
                        line(0., step * i as f32, px(area.width), STROKE_DIVIDER, ink);
                    }
                }
                if let Some(x) = guides.0 {
                    line(x, 0., STROKE_CONTROL, px(area.height), colors.accent);
                }
                if let Some(y) = guides.1 {
                    line(0., y, px(area.width), STROKE_CONTROL, colors.accent);
                }
            },
        )
        .absolute()
        .inset_0();
        let targets = model.visible().into_iter().filter_map(|t| {
            let mut rect = model.bounds(t, area)?;
            if let Some((x, y)) = model.joystick_center(t) {
                rect.x = x - rect.width * 0.5;
                rect.y = y - rect.height * 0.5;
            }
            let widget = model.widget(t)?;
            let travel = rect.width.min(rect.height) * 0.425;
            let (dx, dy) = model.joystick(t).unwrap_or_default();
            let face = Face {
                rect,
                selected: !model.testing && model.selected() == Some(t),
                down: model.pressed(t),
                knob: (dx * travel, dy * travel),
            };
            Some(face.draw(t, &widget, colors, None))
        });
        let mut board = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .child(plane)
            .children(targets);
        if model.dragging()
            && let Some(target) = model.selected()
            && let Some(rect) = model.bounds(target, area)
        {
            let info = format!(
                "X {:.0}   Y {:.0}    ·    {:.0} × {:.0} dp",
                rect.x, rect.y, rect.width, rect.height
            );
            let pill = TEXT_LABEL.label(
                div()
                    .bg(colors.surface)
                    .px(ui_length(SPACE_S3))
                    .py(ui_length(SPACE_S2))
                    .g2(Curve::Control),
                info,
            );
            board = board.child(
                row()
                    .absolute()
                    .w_full()
                    .justify_center()
                    .when_else(
                        rect.center().1 > area.height * 0.5,
                        |d| d.top(ui_length(SPACE_S3)),
                        |d| d.bottom(ui_length(SPACE_S3)),
                    )
                    .child(pill),
            );
        }
        board
    }
}

// Rendering is independent of pointer ownership. The editor supplies normalized
// stick travel above. The live surface receives an already constrained offset.
#[derive(Clone, Copy)]
struct Face {
    rect: Rect,
    selected: bool,
    down: bool,
    knob: (f32, f32),
}

impl Face {
    // Imported circular controls may have unequal dimensions. Native hit
    // testing always uses the smaller diameter around the original center.
    fn bounds(self, round: bool) -> Rect {
        if !round || self.rect.width == self.rect.height {
            return self.rect;
        }
        let d = self.rect.width.min(self.rect.height);
        let (x, y) = self.rect.center();
        Rect {
            x: x - d * 0.5,
            y: y - d * 0.5,
            width: d,
            height: d,
        }
    }

    fn draw(self, target: Target, w: &TouchWidget, colors: Palette, live: Option<&Window>) -> Div {
        let Self {
            selected,
            down,
            knob,
            ..
        } = self;
        let joystick = w.kind == WidgetKind::Joystick;
        let round = joystick || w.shape == WidgetShape::Circle;
        let rect = self.bounds(round);
        let fill = if down {
            colors.accent
        } else if selected {
            colors.surface_selected
        } else {
            colors.surface
        };
        let ink = if down {
            colors.on_accent
        } else if selected {
            colors.accent_ink
        } else {
            colors.text
        };
        let edge = if live.is_some() {
            if down {
                colors.on_accent
            } else {
                colors.text.opacity(0.85)
            }
        } else if selected || down {
            colors.accent
        } else {
            colors.border_control
        };
        let stroke = if selected || (live.is_some() && down) {
            STROKE_FOCUS
        } else {
            STROKE_CONTROL
        };
        let alpha = if selected || down { 1. } else { w.opacity };
        let background = if live.is_some() && joystick {
            fill.opacity(0.65)
        } else if live.is_some() && !matches!(target, Target::Widget(_)) {
            fill.opacity(if down { 0.87 } else { 0.60 })
        } else {
            fill
        };
        let mut tile = row()
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .justify_center()
            .text_color(ink)
            .opacity(alpha)
            .bg(background)
            .border(stroke)
            .border_color(edge)
            // These are the game's circular hit shapes, not launcher buttons.
            .when_else(
                round,
                |d| d.rounded_full(),
                |d| d.g2_stroke(Curve::Control, stroke),
            );
        tile = match target {
            Target::Settings | Target::Input => {
                let icon = if target == Target::Settings {
                    IconName::Settings
                } else {
                    IconName::Keyboard
                };
                let size = live.map_or(ICON_MEDIUM, |window| {
                    px(rect.width.min(rect.height) * 0.5 / rem_scale(window))
                });
                tile.child(crate::design_system::sized_icon(icon, size))
            }
            Target::Widget(_) if joystick => {
                let (dx, dy) = knob;
                let diameter = rect.width.min(rect.height);
                let thumb = diameter * 0.36;
                tile.child(
                    div()
                        .relative()
                        .size(px(thumb))
                        .left(px(dx))
                        .top(px(dy))
                        .when(live.is_some(), |d| {
                            d.border(STROKE_CONTROL).border_color(ink)
                        })
                        .bg(if down { ink } else { colors.accent })
                        .rounded_full(),
                )
            }
            Target::Widget(_) => {
                if let Some(icon) = w.icon {
                    // Widget bounds are in game dp, independent of launcher text scaling.
                    let side = px(rect.width.min(rect.height) * 0.5);
                    tile.child(
                        crate::design_system::control_glyph(icons::glyph(icon), ICON_MEDIUM)
                            .size(side),
                    )
                } else {
                    let label = if w.label.is_empty() { "?" } else { &w.label };
                    let scale = live.map_or(1., |window| label_scale(label, rect, round, window));
                    tile.child(TEXT_ACTION.label_scaled(
                        div().min_w_0().truncate().text_center(),
                        label.to_owned(),
                        scale,
                    ))
                }
            }
        };
        if selected && matches!(target, Target::Widget(_)) {
            for (left, top) in [(true, true), (false, true), (true, false), (false, false)] {
                let offset = -SPACE_S1;
                tile = tile.child(
                    div()
                        .absolute()
                        .size(SPACE_S2)
                        .when_else(left, |d| d.left(offset), |d| d.right(offset))
                        .when_else(top, |d| d.top(offset), |d| d.bottom(offset))
                        .bg(colors.accent)
                        .g2(Curve::Thumb),
                );
            }
        }
        tile
    }
}

fn rem_scale(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}

// Imported labels may be wider than the game button. Fit the actual text run
// rather than substituting an ellipsis for a binding during play.
fn label_scale(label: &str, rect: Rect, round: bool, window: &Window) -> f32 {
    let mut style = window.text_style();
    let font = TEXT_ACTION.size;
    style.font_weight = gpui_kit::FontWeight::MEDIUM;
    let width = bamboo_ui_widgets::staging::line_width(label, font, &style, window);
    let available = rect.width * if round { 0.8 } else { 0.92 };
    let height = rect.height * 0.38 / f32::from(font);
    (available / width.max(1.)).min(height).min(1.) / rem_scale(window)
}

#[cfg(any(target_os = "android", test))]
#[path = "live.rs"]
mod live;

#[cfg(target_os = "android")]
pub(crate) use live::hud_room;

#[cfg(target_os = "android")]
pub(crate) fn live_board(
    profile: &bamboo_core::touch_controls::TouchProfile,
    data: &[f32],
    window: &Window,
    cx: &gpui_kit::App,
) -> (Div, bool) {
    live::draw(profile, data, window, palette(cx))
}
