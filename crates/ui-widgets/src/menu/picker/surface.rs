// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// DropdownOverlay.kt, MochiMetaball.kt and MetaballShaders.kt.

mod blend;
pub(super) mod clip;

use super::{Shared, picker_motion::Frame};
use crate::design_system::tokens::{Palette, RADIUS_CONTROL, mix_color};
use crate::design_system::{Button, ButtonFace, Curve, palette};
use crate::menu::menu_shadow;
use gpui_kit::{
    App, Bounds, Corners, Hsla, IntoElement, Path, PathBuilder, Pixels, Point, Styled as _, canvas,
    deferred, point, px, size,
};
use std::cell::Cell;

thread_local! {
    // Scoped to the synchronous trigger builder. Some field faces also open
    // ordinary action menus, where they must keep painting their own background.
    static ANCHOR: Cell<Option<(Shared, bool)>> = const { Cell::new(None) };
}

pub(super) fn trigger<T>(build: impl FnOnce(bool) -> T, open: bool, state: &Shared) -> T {
    {
        let mut state = state.borrow_mut();
        state.action_anchor = false;
        state.anchor_fill = None;
        state.split_width = None;
        state.split_face = None;
    }
    let previous = ANCHOR.replace(Some((state.clone(), open)));
    let face = build(open);
    ANCHOR.set(previous);
    face
}

/// While the menu owns the background, keep the original button for its ink,
/// focus and hit box. A second hover fill would outline the join.
pub(in crate::menu) fn action_button(button: Button) -> Button {
    let Some((state, true)) = ANCHOR.take() else {
        return button;
    };
    state.borrow_mut().action_anchor = true;
    button.surface_opacity(0.)
}

/// Let the unified surface paint the trigger's live tint behind its sharp ink.
pub(crate) fn take_anchor_fill() -> Option<impl Fn(Hsla)> {
    let (state, true) = ANCHOR.take()? else {
        return None;
    };
    Some(move |color| state.borrow_mut().anchor_fill = Some(color))
}

/// A split action has one painted face. Use its transform once, instead of
/// applying the picker's independent pressure scale over the button spring.
pub(crate) fn take_split_anchor(menu_width: Pixels) -> Option<impl Fn(Hsla, ButtonFace)> {
    let (state, open) = ANCHOR.take()?;
    // The very first DOWN needs the divider even with no overlay to paint.
    state.borrow_mut().split_width = Some(menu_width);
    open.then_some(move |fill, face| {
        let mut state = state.borrow_mut();
        state.anchor_fill = Some(fill);
        state.split_face = Some(face);
    })
}

#[derive(Clone, Copy)]
struct Blob {
    rect: Bounds<f32>,
    radius: f32,
}

impl Blob {
    const N: f32 = Curve::EXPONENT;

    fn new(rect: Bounds<f32>, radius: f32) -> Self {
        let limit = rect.size.width.min(rect.size.height) * 0.5;
        Self {
            rect,
            radius: radius.min(limit),
        }
    }

    fn distance(self, p: Point<f32>) -> f32 {
        let delta = p - self.rect.center();
        let x = delta.x.abs() - self.rect.size.width * 0.5 + self.radius;
        let y = delta.y.abs() - self.rect.size.height * 0.5 + self.radius;
        if x.min(y) <= 0. {
            return x.max(y) - self.radius;
        }
        (x.powf(Self::N) + y.powf(Self::N)).powf(1. / Self::N) - self.radius
    }
}

#[derive(Clone, Copy)]
struct Surface {
    chip: Blob,
    tray: Blob,
    hull: Blob,
    fuse: f32,
    band: Option<blend::Band>,
}

impl Surface {
    fn from_frame(frame: &Frame) -> Self {
        let chip = Blob::new(
            Bounds::new(
                point(frame.anchor_x, frame.anchor_y),
                size(frame.anchor_width, frame.anchor_height),
            ),
            frame.anchor_radius,
        );
        let tray = Blob::new(
            Bounds::new(point(frame.x, frame.y), size(frame.width, frame.height)),
            frame.radius,
        );
        Self::new(chip, tray, frame.neck)
    }

    fn new(chip: Blob, tray: Blob, fuse: f32) -> Self {
        // The hull must contain both original outlines during a pull.
        let hull = Blob {
            rect: chip.rect.union(&tray.rect),
            radius: chip.radius.min(tray.radius),
        };
        Self {
            chip,
            tray,
            hull,
            fuse,
            band: None,
        }
    }

    fn separate(&self) -> bool {
        let a = self.chip.rect;
        let b = self.tray.rect;
        let gap = (a.top() - b.bottom()).max(b.top() - a.bottom());
        gap >= self.fuse
    }

    fn distance(&self, p: Point<f32>) -> f32 {
        let a = self.chip.distance(p);
        let b = self.tray.distance(p);
        let outer = self.union(a, b, p);
        match self.band {
            Some(band) => band.distance(outer, a, b),
            None => outer,
        }
    }

    fn union(&self, a: f32, b: f32, p: Point<f32>) -> f32 {
        if self.fuse <= 0.02 {
            return a.min(b);
        }
        let h = (self.fuse - (a - b).abs()).max(0.) / self.fuse;
        let union = a.min(b) - h * h * self.fuse * 0.25;
        union.max(self.hull.distance(p))
    }

    // Start at the outward edge of each body. They share a contour once the
    // neck closes the gap, even if neither center lies above the other body.
    fn rim(&self, blob: Blob, dy: f32) -> Option<Edge> {
        let mut inner = blob.rect.center().map(f32::round);
        let step = point(0., dy);
        if self.band.is_some() {
            // A tray pulled over the anchor may cover its center while a
            // thin colored cap on the far side of the anchor is still visible.
            for _ in 0..blob.rect.size.height.ceil() as usize {
                if self.distance(inner) < 0. {
                    break;
                }
                inner += step;
            }
        }
        if self.distance(inner) >= 0. {
            return None;
        }
        for _ in 0..=self.hull.rect.size.height.ceil() as usize {
            if self.distance(inner + step) >= 0. {
                return Some(Edge(inner + step, inner));
            }
            inner += step;
        }
        None
    }

    // Follow only the zero contour, visiting one grid square at a time. Linear
    // interpolation gives subpixel positions. A horizontal span per row would
    // fill the open space beside an offset neck when the tray swings past it.
    fn trace(&self, start: Edge, other: Edge, mut emit: impl FnMut(Point<f32>)) -> Option<bool> {
        let mut edge = start;
        let mut a = self.distance(start.0);
        let mut b = self.distance(start.1);
        let mut joined = false;
        // Bound work by the perimeters of both bodies, including a narrow neck.
        let bounds = if self.band.is_some() {
            self.chip.rect
        } else {
            self.hull.rect
        };
        let span = bounds.size.width + bounds.size.height;
        for _ in 0..8 * (span.ceil() as usize + 2) {
            joined |= edge == other;
            let Edge(outside, inside) = edge;
            let across = inside - outside;
            emit(outside + across * (a / (a - b)));

            let step = point(-across.y, across.x);
            let left = outside + step;
            let right = inside + step;
            // Each square inherits both distances on its incoming edge.
            let l = self.distance(left);
            let r = self.distance(right);
            // Diagonally opposite corners can meet just as the neck breaks.
            (edge, a, b) = if l < 0. && (r < 0. || self.distance((outside + right) * 0.5) < 0.) {
                (Edge(outside, left), a, l)
            } else if r >= 0. {
                (Edge(right, inside), r, b)
            } else {
                (Edge(left, right), l, r)
            };
            if edge == start {
                return Some(joined);
            }
        }
        None
    }

    fn path(&self, origin: Point<Pixels>) -> Option<Path> {
        let mut builder = PathBuilder::fill();
        let mut outline = |surface: &Self, start, other| {
            let mut last = None::<Point<Pixels>>;
            let mut pending = None::<Point<Pixels>>;
            let joined = surface.trace(start, other, |p| {
                let p = origin + p.map(px);
                // Keep one segment for each straight side, even on a long list.
                if let Some(a) = last {
                    if let Some(b) = pending
                        && !(a.x == b.x && b.x == p.x || a.y == b.y && b.y == p.y)
                    {
                        builder.line_to(b);
                        last = Some(b);
                    }
                    pending = Some(p);
                } else {
                    builder.move_to(p);
                    last = Some(p);
                }
            });
            if let Some(p) = pending {
                builder.line_to(p);
            }
            builder.close();
            joined
        };
        let dy = (self.tray.rect.center().y - self.chip.rect.center().y).signum();
        let chip = self.rim(self.chip, -dy)?;
        if self.band.is_some() {
            outline(self, chip, chip)?;
            return builder.build().ok();
        }
        let tray = self.rim(self.tray, dy)?;
        if !outline(self, chip, tray)? {
            outline(self, tray, chip)?;
        }
        // A hole for a custom trigger would give the join two independent
        // antialiased edges, exposing a dark line of shadow between them.
        builder.build().ok()
    }
}

// A directed grid edge from the exterior to the interior.
#[derive(Clone, Copy, PartialEq)]
struct Edge(Point<f32>, Point<f32>);

fn cover_fill(colors: Palette, custom: bool, tint: f32) -> Hsla {
    let panel = if custom {
        colors.paper()
    } else {
        colors.icon_menu_surface()
    };
    mix_color(colors.secondary_container, panel, tint)
}

pub(super) fn layer(
    frame: &Frame,
    owns_anchor: bool,
    scale: f32,
    state: &Shared,
    cx: &App,
) -> impl IntoElement + use<> {
    let colors = palette(cx);
    let tint = frame.tint * frame.tint;
    let mut shadow = menu_shadow(scale, cx);
    for layer in &mut shadow {
        layer.color = layer.color.opacity(frame.shadow);
    }

    let Surface {
        chip, tray, fuse, ..
    } = Surface::from_frame(frame);
    let opacity = frame.opacity;
    // A ghost action has no solid resting surface. Return the joined fill
    // to transparent with the tray instead of leaving a blank lobe behind.
    let action_fill = colors.floating_surface().opacity(frame.content.sqrt());
    let state = state.clone();
    let height = f32::from(state.borrow().anchor.size.height);
    let priority = super::paint_priority(&state);
    let paint = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            // The selected label can still be changing width this frame. Follow
            // the newly measured slot and the host's final, clamped placement.
            let state = state.borrow();
            let live = state.anchor;
            let chip_color = state
                .anchor_fill
                .unwrap_or_else(|| colors.control_surface());
            let cover = state.icon.is_some();
            let paint_anchor =
                cover || owns_anchor || state.action_anchor || state.anchor_fill.is_some();
            // DropdownOverlay applies detachedPanelTint to both the tray's
            // base color and the blend weight of the two bodies.
            let (chip_color, tray_color) = if cover {
                let fill = cover_fill(colors, state.custom, tint);
                (fill, fill)
            } else if state.group.is_some() {
                (chip_color, colors.floating_surface())
            } else if state.action_anchor {
                (action_fill, action_fill)
            } else {
                (
                    chip_color,
                    mix_color(chip_color, colors.floating_surface(), tint),
                )
            };
            let chip_rect = if !cover && height > 0. && !live.is_empty() {
                let center = (live.center() - bounds.origin).map(f32::from);
                if let Some(face) = state.split_face {
                    let width = live.size.width + face.outset.x * 2.;
                    let height = live.size.height + face.outset.y * 2.;
                    Bounds::centered_at(
                        center + face.offset.map(f32::from),
                        size(f32::from(width), f32::from(height)),
                    )
                } else {
                    let size = live.size.map(f32::from) * (chip.rect.size.height / height);
                    Bounds::centered_at(center, size)
                }
            } else {
                chip.rect
            };
            // Match the resting radius while the popover takes over painting it.
            let radius = if cover || owns_anchor || state.split_face.is_some() {
                f32::MAX
            } else {
                f32::from(RADIUS_CONTROL) * scale.max(1.)
            };
            let chip = Blob::new(chip_rect, radius);
            let rect = |blob: Blob| blob.rect.map(px) + bounds.origin;
            let visible =
                opacity > 0.001 && tray.rect.size.height > 1. && tray.rect.size.width > 1.;
            if visible {
                window.paint_drop_shadows(rect(tray), Corners::all(px(tray.radius)), &shadow);
                if cover
                    && fuse == 0.
                    && tray.rect.contains(&chip.rect.origin)
                    && tray.rect.contains(&chip.rect.bottom_right())
                {
                    Curve::Uniform(px(tray.radius)).paint(rect(tray), tray_color, window);
                    return;
                }
                let surface = Surface::new(chip, tray, fuse);
                if state.group.is_none()
                    && !live.is_empty()
                    && !surface.separate()
                    && let Some(path) = surface.path(bounds.origin)
                {
                    surface.paint(path, bounds.origin, chip_color, tray_color, scale, window);
                    return;
                }
                Curve::Uniform(px(tray.radius)).paint(
                    rect(tray),
                    tray_color.opacity(opacity),
                    window,
                );
            }
            if paint_anchor {
                Curve::Uniform(px(chip.radius)).paint(rect(chip), chip_color, window);
            }
        },
    )
    .absolute()
    .inset_0();

    deferred(paint).with_priority(priority - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::picker_motion::Morph;
    use std::time::{Duration, Instant};

    #[test]
    fn filter_sort_and_import_start_tonal_and_end_on_their_panel() {
        use crate::design_system::Appearance;

        for mode in [Appearance::Light, Appearance::Dark] {
            let c = mode.default_palette();
            for (custom, panel) in [(true, c.paper()), (false, c.icon_menu_surface())] {
                assert_eq!(cover_fill(c, custom, 0.), c.secondary_container);
                assert_eq!(cover_fill(c, custom, 1.), panel);
                let mid = cover_fill(c, custom, 0.5);
                assert_eq!(mid.a, 1.);
                assert!((mid.l - (c.secondary_container.l + panel.l) * 0.5).abs() < 0.001);
            }
        }
    }

    #[test]
    fn opening_a_full_radius_trigger_preserves_its_g2_corners() {
        let rect = Bounds::new(point(0., 0.), size(108., 36.));
        let chip = Blob::new(rect, f32::MAX);
        assert!(chip.distance(point(4.5, 4.5)) < 0.);
        assert!(chip.distance(point(3., 3.)) > 0.);
    }

    #[test]
    fn overflow_releases_its_surface_after_dismissal() {
        let state = Shared::default();
        for visible in [false, true, true, false] {
            let _ = trigger(
                |_| action_button(Button::new("more", "More")),
                visible,
                &state,
            );
            assert_eq!(state.borrow().action_anchor, visible);
            assert!(take_anchor_fill().is_none());
        }
    }

    #[test]
    fn only_an_open_picker_accepts_the_trigger_tint() {
        let state = Shared::default();
        let tint = Hsla::from(gpui_kit::rgb(0x333936));
        let build = |open| {
            let paint = take_anchor_fill();
            assert_eq!(paint.is_some(), open);
            if let Some(paint) = paint {
                paint(tint);
            }
            Button::new("test-trigger", "aa")
        };
        let _ = trigger(build, true, &state);
        assert_eq!(state.borrow().anchor_fill, Some(tint));
        assert!(take_anchor_fill().is_none());
        let _ = trigger(build, false, &state);
        assert_eq!(state.borrow().anchor_fill, None);
    }

    fn returning(up: bool, ms: u64) -> Surface {
        let now = Instant::now();
        let mut morph = Morph::default();
        let height = if up {
            morph.set_anchor(184., 38.);
            688.
        } else {
            morph.set_anchor(165., 34.);
            172.
        };
        morph.frame(now, false, true, up, 232., height, 1.);
        morph.set_closing(now, true, false);
        let time = now + Duration::from_millis(ms);
        Surface::from_frame(&morph.frame(time, true, false, up, 232., height, 1.))
    }

    fn connected(s: &Surface) -> bool {
        let dy = (s.tray.rect.center().y - s.chip.rect.center().y).signum();
        let a = s.rim(s.chip, -dy).unwrap();
        let b = s.rim(s.tray, dy).unwrap();
        s.trace(a, b, |p| {
            assert!(s.hull.rect.dilate(0.01).contains(&p));
            assert!(s.chip.distance(p) > -0.1);
            assert!(s.tray.distance(p) > -0.1);
        })
        .expect("closed contour")
    }

    #[test]
    fn returning_tray_has_no_second_outline_inside_the_settings_label() {
        // The three-row picker at downclose/16, /19 and the last visible seed.
        for ms in [190, 220, 245, 260, 290] {
            let s = returning(false, ms);
            assert!(s.tray.rect.intersects(&s.chip.rect));
            assert!(!s.separate());
            assert!(connected(&s));
            assert!(s.path(Point::default()).is_some());
        }
        let end = returning(false, 290);
        for x in 67..232 {
            let p = point(x as f32, end.chip.rect.bottom());
            assert!((end.distance(p) - end.chip.distance(p)).abs() < 0.01);
        }
    }

    #[test]
    fn tall_list_detaches_then_rejoins_the_custom_trigger_from_above() {
        // upclose/10 shows the drop impulse leaving a large intentional gap.
        let far = returning(true, 70);
        let gap = far.chip.rect.top() - far.tray.rect.bottom();
        assert!((gap - 62.).abs() < 2.);
        assert!(far.separate());
        assert!(!connected(&far));

        let near = returning(true, 220);
        assert!(near.tray.rect.bottom() < near.chip.rect.top());
        assert!(!near.separate());
        assert!(connected(&near));
        assert!(near.path(Point::default()).is_some());
    }

    #[test]
    fn wide_dark_picker_has_no_interior_edge_where_the_two_bodies_meet() {
        let chip = Blob::new(Bounds::new(point(5., 20.), size(522., 42.)), 21.);
        let tray = Blob::new(Bounds::new(point(6., 60.), size(520., 230.)), 26.);
        let s = Surface::new(chip, tray, 28.);
        assert!(connected(&s));
        let dark = Hsla::from(gpui_kit::rgb(0x302829));
        assert_eq!(s.fill(dark, dark, 1.).as_solid(), Some(dark));
        for x in 32..500 {
            let at = point(x as f32, chip.rect.bottom());
            assert!(s.distance(at) < -1.);
        }
    }

    #[test]
    fn dragging_across_the_gap_and_reversing_keeps_the_same_surface() {
        let now = Instant::now();
        let mut morph = Morph::default();
        morph.set_anchor(165., 34.);
        morph.frame(now, false, true, false, 232., 172., 1.);
        morph.set_view(149.5, -25., -100., Some((90., -240.)));
        let mut sample = |ms, closing| {
            let time = now + Duration::from_millis(ms);
            Surface::from_frame(&morph.frame(time, closing, false, false, 232., 172., 1.))
        };
        for ms in (10..400).step_by(10) {
            sample(ms, false);
        }
        let pulled = sample(400, false);
        assert!(pulled.tray.rect.top() < pulled.chip.rect.bottom());
        assert!(pulled.fuse > 0. && connected(&pulled));
        for closing in [true, false] {
            let interrupted = sample(400, closing);
            assert_eq!(interrupted.tray.rect, pulled.tray.rect);
            assert_eq!(interrupted.fuse, pulled.fuse);
            assert!(connected(&interrupted));
        }
    }
}
