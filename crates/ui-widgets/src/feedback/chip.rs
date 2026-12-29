// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiChip.kt, ButtonCore.kt and MochiMorphIcon.kt, adapted to GPUI's fixed
// button hit areas and the launcher's selectable palette.

use crate::design_system::{
    Button, ButtonMotion, Continuous as _, ControlSize, Curve, FollowSpring, palette, tokens::*,
};
use crate::{row, staging::line_width};
use gpui_kit::{
    App, ElementId, FontWeight, Hsla, IntoElement, ParentElement as _, PathBuilder, RenderOnce,
    SharedString, Styled as _, Window, canvas, div, point, px,
};
use std::{cell::Cell, f32::consts::TAU, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Single,
    Multiple,
}

pub(crate) fn choice(
    id: impl Into<ElementId>,
    spoken: impl Into<SharedString>,
    label: SharedString,
    selected: bool,
    kind: Kind,
) -> Button {
    let id = id.into();
    Button::animated(
        id.clone(),
        spoken,
        MOTION_FAST.as_millis() as u64,
        move |press| Face {
            id,
            label,
            selected,
            kind,
            press,
        },
    )
    .size(ControlSize::Small)
    .focus_curve(Curve::Pill)
    .selected_in_content(selected)
}

#[derive(IntoElement)]
struct Face {
    id: ElementId,
    label: SharedString,
    selected: bool,
    kind: Kind,
    press: ButtonMotion,
}

#[derive(Clone, Copy)]
struct Selection {
    color: FollowSpring,
    slot: FollowSpring,
    stroke: FollowSpring,
    target: f32,
    last: Instant,
}

impl Selection {
    fn rest(target: f32, now: Instant) -> Self {
        let spring = FollowSpring::rest(target);
        Self {
            color: spring,
            slot: spring,
            stroke: spring,
            target,
            last: now,
        }
    }

    fn advance(&mut self, target: f32, check: bool, reduced: bool, now: Instant) -> bool {
        if reduced {
            *self = Self::rest(target, now);
            return false;
        }

        // Time spent idle before the click is not part of the transition.
        let dt = if self.target == target {
            now.saturating_duration_since(self.last).as_secs_f32()
        } else {
            self.target = target;
            0.
        };
        self.last = now;
        let step = |spring: &mut FollowSpring, response, damping| {
            if *spring == FollowSpring::rest(target) {
                return false;
            }
            spring.step(target, dt, response, damping);
            if (spring.position - target).abs() < 0.001 && spring.velocity.abs() < 0.01 {
                *spring = FollowSpring::rest(target);
                return false;
            }
            true
        };
        // Compose Animatable's default spring, then the independent CheckSlot
        // and MochiDrawIcon springs. Reversals keep each velocity.
        let mut moving = step(&mut self.color, TAU / 1500_f32.sqrt(), 1.);
        if check {
            moving |= step(&mut self.slot, 0.44, 0.90);
            moving |= step(&mut self.stroke, 0.70, 1.);
        }
        moving
    }
}

fn inks(c: Palette, selected: f32) -> (Hsla, Hsla) {
    // MochiDefaults.solidFill replaces the tint's alpha before compositing.
    let dark = c.canvas.l < 0.5;
    let mut secondary = c.secondary_label;
    secondary.a = if dark { 0.18 } else { 0.10 };
    let container = c.solid_fill(secondary);
    (
        container.blend(c.accent.opacity(selected)),
        c.text.blend(c.on_accent.opacity(selected)),
    )
}

fn press_scale(width: f32, depth: f32) -> f32 {
    1. + depth * (2. * logical::SPACE_S1 / width).min(0.06)
}

impl RenderOnce for Face {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let target = f32::from(self.selected);
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let state = window.use_keyed_state((self.id, "chip-selection"), cx, |_, _| {
            Cell::new(Selection::rest(target, now))
        });
        let state = state.read(cx);
        let mut selection = state.get();
        let multiple = self.kind == Kind::Multiple;
        if selection.advance(target, multiple, reduced, now) {
            window.request_animation_frame();
        }
        state.set(selection);

        let depth = self.press.depth.clamp(0., 1.);
        let amount = selection.color.position.clamp(0., 1.);
        let (fill, ink) = inks(palette(cx), amount);
        let density = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let text = line_width(&self.label, TEXT_ACTION.size * density, &style, window);
        let slot = if multiple {
            (ICON_SMALL + SPACE_TIGHT) * selection.slot.position.clamp(0., 1.)
        } else {
            SPACE_S0
        };
        let width = px((text / density).ceil()) + METRIC_CHIP_PADDING * 2. + slot;
        let scale = if reduced {
            1.
        } else {
            press_scale(width.into(), depth)
        };
        let grow = (scale - 1.) * 0.5;
        let check = (slot > SPACE_S0).then(|| {
            div()
                .flex_none()
                .w(ui_length(slot * scale))
                .overflow_hidden()
                .child(check_mark(selection.stroke.position, scale, ink))
        });

        // Scale only the painted surface. The group keeps its original slots
        // while a press is handed off to a scroll.
        div()
            .relative()
            .max_w_full()
            .w(ui_length(width))
            .h(ui_length(METRIC_CHIP_HEIGHT))
            .child(
                row()
                    .absolute()
                    .left(ui_length(-width * grow))
                    .right(ui_length(-width * grow))
                    .top(ui_length(-METRIC_CHIP_HEIGHT * grow))
                    .h(ui_length(METRIC_CHIP_HEIGHT * scale))
                    .gap_0()
                    .justify_center()
                    // The outer width includes full chip padding. Give the centered
                    // text room for independently snapped glyphs at fractional zoom.
                    .px(ui_length((METRIC_CHIP_PADDING - SPACE_MICRO) * scale))
                    .bg(fill)
                    .g2(Curve::Pill)
                    .text_color(ink)
                    .children(check)
                    .child(TEXT_ACTION.label_scaled(
                        div().flex_1().min_w_0().text_center().truncate(),
                        self.label,
                        scale,
                    )),
            )
    }
}

// CheckVector: M5 12.5 l4.5 4.5 L19 7.5. Both diagonals have the same slope,
// so the x distance also measures progress along the path.
fn check_mark(progress: f32, scale: f32, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let length = 14. * progress.clamp(0., 1.);
            if length <= 0. {
                return;
            }
            let unit = bounds.size.width / 24.;
            let at = |x: f32, y: f32| bounds.origin + point(unit * x, unit * y);
            let mut path = PathBuilder::stroke(unit * 2.4);
            path.move_to(at(5., 12.5));
            let first = length.min(4.5);
            path.line_to(at(5. + first, 12.5 + first));
            if length > first {
                path.line_to(at(5. + length, 17. - (length - first)));
            }
            if let Ok(shape) = path.build() {
                window.paint_path(shape, ink);
            }
        },
    )
    .flex_none()
    .size(ui_length(ICON_SMALL * scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_pressed_chip_grows_by_six_percent_or_four_units_per_side() {
        assert_eq!(press_scale(44., 1.), 1.06);
        assert_eq!(press_scale(200., 1.), 1.04);
        assert_eq!(press_scale(44., 0.), 1.);
    }

    #[test]
    fn every_selected_filter_uses_the_accent_and_its_foreground() {
        use crate::design_system::Appearance;
        for mode in [Appearance::Light, Appearance::Dark] {
            for c in [mode.default_palette(), mode.palette_for(Some(0xb02fc2))] {
                let (idle, text) = inks(c, 0.);
                assert_eq!(idle.a, 1.);
                assert_ne!(idle, c.canvas);
                assert_eq!(text, c.text);
                assert_ne!(idle, c.accent);
                assert_eq!(inks(c, 1.), (c.accent, c.on_accent));
            }
        }
    }

    #[test]
    fn the_check_draws_behind_its_slot_and_reverses_without_resetting() {
        let now = Instant::now();
        let mut state = Selection::rest(0., now);
        assert!(!state.advance(0., true, false, now));
        let click = now + Duration::from_secs(5);
        assert!(state.advance(1., true, false, click));
        assert_eq!(state.color.position, 0.);
        let frame = click + Duration::from_millis(30);
        assert!(state.advance(1., true, false, frame));
        assert!(state.color.position > state.slot.position);
        assert!(state.slot.position > state.stroke.position);
        let stroke = state.stroke;
        assert!(state.advance(0., true, false, frame));
        assert_eq!(state.stroke, stroke);
        assert!(!state.advance(0., true, true, frame));
        assert_eq!(state.stroke, FollowSpring::rest(0.));
        assert_eq!(state.slot, FollowSpring::rest(0.));
        assert_eq!(state.color, FollowSpring::rest(0.));
    }
}
