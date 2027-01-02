mod bar;
pub(super) mod follow;
mod rail;
mod sidebar;
mod tabs;
pub use sidebar::{SidebarLayout, SidebarRow};

use super::{
    Button, ButtonMotion, Continuous, Curve,
    motion::fade_easing,
    press::PressContact,
    tokens::{MOTION_FADE_IN, MOTION_FADE_OUT, Palette},
};
use follow::Ink;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Div, ElementId, Hsla, ParentElement as _, SharedString, Styled, Window, div};
use std::{cell::Cell, time::Instant};
pub use tabs::TabScroll;

#[derive(Default)]
pub struct NavigationMarker(Cell<Option<Ink>>);

#[derive(Clone, Copy)]
pub struct MarkerFrame {
    pub left: f32,
    pub width: f32,
    pub curve: Curve,
    stretch: f32,
    droplet: f32,
    lift: f32,
}

impl MarkerFrame {
    /// The sidebar label takes the selected color as the marker covers it.
    fn sidebar_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        bounds: [f32; 2],
        inset: f32,
        active: bool,
        rail_page: bool,
        c: Palette,
        content: impl FnOnce(ButtonMotion, Hsla) -> Div + 'static,
    ) -> Button {
        let curve = self.curve;
        let cover = self.coverage(bounds[0], bounds[1]);
        let duration = super::ICON_HOVER_MS;
        Button::animated(id, label, duration, move |f| {
            let f = sidebar_motion(f, rail_page);
            let [hover, press] = sidebar_feedback(f, active, cover);
            let (overlay, muted) = sidebar_contact(&c, press);
            let rest = muted.blend(c.text.opacity(f.tint));

            // G2 appends its paint layer. Install it before the label and glyph.
            let face = div()
                .relative()
                .bg(c.surface_hover.opacity(hover))
                .g2(curve)
                .text_color(rest.blend(c.on_selected.opacity(cover)))
                .when(press > 0., |row| {
                    row.child(div().absolute().inset_0().bg(overlay).g2(curve))
                })
                .child(content(f, muted));
            div().py(gpui_kit::px(inset)).child(face)
        })
        .focus_curve(curve)
        .selected_in_content(active)
    }

    // Copyright 2026 mochi-compose contributors
    // SPDX-License-Identifier: Apache-2.0
    // MochiTabRow.kt: position is a logical index. Interpolate adjacent
    // measured edges, so the line and text agree even across unequal tabs.
    pub fn tab_selection(&self, index: usize) -> f32 {
        (1. - (self.left - index as f32).abs()).clamp(0., 1.) * self.width
    }

    pub fn tab_color(&self, index: usize, colors: Palette) -> gpui_kit::Hsla {
        super::tokens::mix_color(
            colors.secondary_label,
            colors.on_selected,
            self.tab_selection(index),
        )
    }

    /// MochiPressIndication uses the stronger of hover and press, without
    /// moving the label or changing the hit area. Touch has no hover state.
    pub fn tab_face(&self, colors: Palette, mut motion: ButtonMotion, opacity: f32) -> Div {
        let face = div().absolute().inset_0();
        if opacity <= 0. || (motion.held && motion.contact.is_none()) {
            return face;
        }
        motion.depth = motion.contact.map_or(0., tab_intensity);
        let overlay = colors.text.opacity(tab_overlay(motion) * opacity);
        face.bg(overlay).g2(self.curve)
    }

    pub fn tab_line(&self, slots: &[[f32; 2]], stroke: f32) -> Option<[f32; 2]> {
        if slots.is_empty() || self.width <= 0. {
            return None;
        }
        let at = self.left.clamp(0., (slots.len() - 1) as f32);
        let i = at as usize;
        let [x, w] = slots[i];
        let [next_x, next_w] = slots[(i + 1).min(slots.len() - 1)];
        let t = at - i as f32;
        let width = w + (next_w - w) * t;
        let center = x + (next_x - x) * t + width * 0.5;
        // The two round caps each extend by half the stroke width.
        let line = 0.64 * width * self.width + stroke;
        Some([center - line * 0.5, line])
    }

    pub fn coverage(&self, left: f32, width: f32) -> f32 {
        let shared = (self.left + self.width).min(left + width) - self.left.max(left);
        (shared / width).clamp(0., 1.)
    }
}

impl NavigationMarker {
    /// Keep the marker moving from its current position, even on rapid reversals.
    pub fn frame(
        &self,
        target: Option<[f32; 2]>,
        curve: Curve,
        window: &Window,
        cx: &App,
    ) -> MarkerFrame {
        self.travel(target, curve, false, window, cx)
    }

    pub fn tab_row(
        &self,
        selected: Option<usize>,
        count: usize,
        window: &Window,
        cx: &App,
    ) -> MarkerFrame {
        let target = selected.filter(|i| *i < count).map(|i| [i as f32, 1.]);
        let mut frame = self.underline(target, Curve::Control, window, cx);
        frame.left =
            (frame.left + (frame.width - 1.) * 0.5).clamp(0., count.saturating_sub(1) as f32);
        frame.width = frame.width.clamp(0., 1.);
        frame
    }

    /// The pager supplies a fractional index while held. Keep this sample as
    /// the spring's starting point, including when a gesture is cancelled.
    pub fn dragged_tab(&self, position: f32) -> MarkerFrame {
        let ink = Ink::change(None, [position, 1.], Instant::now(), true, true);
        self.0.set(Some(ink));
        MarkerFrame {
            left: position,
            width: 1.,
            curve: Curve::Control,
            stretch: 0.,
            droplet: 0.,
            lift: 1.,
        }
    }

    pub fn underline(
        &self,
        target: Option<[f32; 2]>,
        curve: Curve,
        window: &Window,
        cx: &App,
    ) -> MarkerFrame {
        self.travel(target, curve, true, window, cx)
    }

    fn travel(
        &self,
        target: Option<[f32; 2]>,
        curve: Curve,
        underline: bool,
        window: &Window,
        cx: &App,
    ) -> MarkerFrame {
        let ink = self.follow(target, underline, window, cx);
        let [left, width] = ink.sample();
        MarkerFrame {
            left,
            width: width.max(0.),
            curve,
            stretch: ink.stretch(),
            droplet: ink.droplet(),
            lift: 1.,
        }
    }

    pub(super) fn follow(
        &self,
        target: Option<[f32; 2]>,
        underline: bool,
        window: &Window,
        cx: &App,
    ) -> Ink {
        let now = Instant::now();
        let last = self.0.get();
        let goal = target.unwrap_or_else(|| {
            let [left, width] = last.map_or([0.; 2], Ink::goal);
            [left + width * 0.5, 0.]
        });
        let ink = Ink::change(last, goal, now, cx.reduce_motion(), underline);
        self.0.set(Some(ink));
        if ink.moving() {
            window.request_animation_frame();
        }
        ink
    }
}

// MochiPressIndication.kt: the down animation continues through the tap
// pulse. A successful release fades from the intensity reached at that time.
fn tab_intensity(contact: PressContact) -> f32 {
    if contact.reduced {
        return f32::from(contact.release.is_none());
    }
    let elapsed = contact.elapsed;
    let end = contact.release.unwrap_or(elapsed).min(elapsed);
    let down = fade_easing(end.as_secs_f32() / MOTION_FADE_IN.as_secs_f32(), 0.2);
    let up = fade_easing(
        (elapsed - end).as_secs_f32() / MOTION_FADE_OUT.as_secs_f32(),
        1.,
    );
    (contact.from + (1. - contact.from) * down) * (1. - up)
}

// MochiSidebar keeps a separate press layer even on a selected row. On touch
// there is no hover tint to keep muted labels readable through that layer.
// Mochi RailDestination has no separate press indication inside the lifted marker.
// Keep hover and focus independent of the pointer's press and release spring.
fn sidebar_motion(mut motion: ButtonMotion, rail_page: bool) -> ButtonMotion {
    if rail_page {
        motion.contact = None;
        motion.icon_depth = 0.;
        // Touch generates a synthetic hover on down. Keep only real mouse hover.
        if motion.touch {
            motion.icon_hover = 0.;
            motion.tint = 0.;
        }
    }
    motion
}

fn sidebar_contact(c: &Palette, press: f32) -> (Hsla, Hsla) {
    let alpha = if c.canvas.l < 0.5 { 0.10 } else { 0.06 };
    let muted = c.text_muted.blend(c.text.opacity(press));
    (c.text.opacity(alpha * press), muted)
}

fn sidebar_feedback(motion: ButtonMotion, selected: bool, cover: f32) -> [f32; 2] {
    let hover = if selected || motion.touch {
        0.
    } else {
        motion.hover * (1. - cover)
    };
    [hover, motion.contact.map_or(0., tab_intensity)]
}

fn tab_overlay(motion: ButtonMotion) -> f32 {
    let hover = if motion.touch {
        0.
    } else {
        motion.hover.max(f32::from(motion.entered.is_some()))
    };
    0.10 * motion.depth.max(0.5 * hover).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design_system::tokens::MOTION_FAST;
    use std::time::Duration;

    #[test]
    fn sidebar_labels_stay_readable_through_the_press_layer() {
        use crate::design_system::theme::contrast;

        for c in [Palette::light(), Palette::dark()] {
            for press in [0., 0.5, 1.] {
                let (overlay, muted) = sidebar_contact(&c, press);
                for base in [c.shell, c.surface_hover, c.surface_selected] {
                    assert!(contrast(muted, base.blend(overlay)) >= 4.5);
                }
                assert!(contrast(c.on_selected, c.surface_selected.blend(overlay)) >= 4.5);
            }
        }
    }

    #[test]
    fn rail_press_only_lifts_the_marker_while_tools_keep_their_feedback() {
        for touch in [false, true] {
            let motion = ButtonMotion {
                touch,
                hover: 1.,
                icon_depth: 1.,
                icon_hover: 1.,
                contact: Some(PressContact {
                    elapsed: MOTION_FADE_IN,
                    release: None,
                    reduced: false,
                    from: 0.,
                }),
                ..ButtonMotion::default()
            };
            let page = sidebar_motion(motion, true);
            assert_eq!(page.icon_scale(), 1.);
            assert_eq!(page.icon_hover, f32::from(!touch));
            assert_eq!(sidebar_feedback(page, true, 1.), [0., 0.]);
            assert_eq!(sidebar_feedback(page, false, 0.), [f32::from(!touch), 0.]);
            let tool = sidebar_motion(motion, false);
            assert_eq!(tool.icon_scale(), motion.icon_scale());
            assert_eq!(sidebar_feedback(tool, true, 1.), [0., 1.]);
        }
    }

    #[test]
    fn sidebar_contact_is_independent_of_selection_and_clears_on_cancel() {
        let mut motion = ButtonMotion::default();
        motion.hover = 1.;
        motion.depth = 1.;
        motion.contact = Some(PressContact {
            elapsed: MOTION_FADE_IN,
            release: None,
            reduced: false,
            from: 0.,
        });
        assert_eq!(sidebar_feedback(motion, true, 1.), [0., 1.]);
        assert_eq!(sidebar_feedback(motion, false, 0.5), [0.5, 1.]);
        motion.touch = true;
        assert_eq!(sidebar_feedback(motion, false, 0.), [0., 1.]);
        motion.contact = None;
        assert_eq!(sidebar_feedback(motion, true, 1.), [0.; 2]);
    }

    #[test]
    fn sidebar_reversal_and_disappearing_selection_stop_requesting_frames() {
        let now = Instant::now();
        let home = [2., 44.];
        let account = [318., 60.];
        let idle = Ink::change(None, home, now, false, false);
        assert!(!idle.moving());
        let away = Ink::change(Some(idle), account, now, false, false);
        let at = now + Duration::from_millis(38);
        let before = Ink::change(Some(away), account, at, false, false);
        let back = Ink::change(Some(away), home, at, false, false);
        assert_eq!(back.sample(), before.sample());
        assert_eq!(back.lag(), before.lag());
        let hidden = [24., 0.];
        let cancel = Ink::change(Some(back), hidden, at, false, false);
        assert_eq!(cancel.sample(), before.sample());
        let mut ink = cancel;
        for step in 1..=180 {
            ink = Ink::change(
                Some(ink),
                hidden,
                at + Duration::from_millis(step * 16),
                false,
                false,
            );
        }
        assert_eq!(ink.sample(), hidden);
        assert!(!ink.moving());
    }

    #[test]
    fn tab_hover_and_press_share_one_overlay_without_a_touch_hover() {
        let mut motion = ButtonMotion::default();
        assert_eq!(tab_overlay(motion), 0.);
        motion.entered = Some(0.);
        assert_eq!(tab_overlay(motion), 0.05);
        motion.touch = true;
        assert_eq!(tab_overlay(motion), 0.);
        motion.depth = 1.;
        assert_eq!(tab_overlay(motion), 0.10);
        motion.touch = false;
        assert_eq!(tab_overlay(motion), 0.10);
    }

    #[test]
    fn tab_light_fades_from_the_release_sample_and_reduced_motion_clears_at_once() {
        let mut contact = PressContact {
            elapsed: Duration::ZERO,
            release: None,
            reduced: false,
            from: 0.,
        };
        assert_eq!(tab_intensity(contact), 0.);
        contact.elapsed = Duration::from_millis(90);
        let peak = tab_intensity(contact);
        assert!((0.8..1.).contains(&peak));
        contact.release = Some(contact.elapsed);
        assert_eq!(tab_intensity(contact), peak);
        contact.elapsed += MOTION_FADE_OUT / 2;
        assert!((0. ..peak).contains(&tab_intensity(contact)));
        contact.elapsed += MOTION_FADE_OUT / 2;
        assert_eq!(tab_intensity(contact), 0.);
        contact.release = None;
        assert_eq!(tab_intensity(contact), 1.);
        contact.elapsed = Duration::ZERO;
        contact.reduced = true;
        assert_eq!(tab_intensity(contact), 1.);
        contact.release = Some(Duration::from_millis(90));
        assert_eq!(tab_intensity(contact), 0.);
    }

    #[test]
    fn tapping_a_far_tab_keeps_one_continuous_line_and_reducing_motion_snaps() {
        // Same six 50px labels as MochiTabRowDesktopTest.tappingAFarTabSlidesWithoutJumping.
        let start = Instant::now();
        let mut ink = Ink::change(None, [0., 1.], start, false, true);
        let goal = [5., 1.];
        let slots: [_; 6] = std::array::from_fn(|i| [50. * i as f32, 50.]);
        let mut last = 25.;
        let mut between = 0;
        for step in 0..=60 {
            let at = start + Duration::from_secs_f32(step as f32 / 60.);
            ink = Ink::change(Some(ink), goal, at, false, true);
            let [left, width] = ink.sample();
            let frame = MarkerFrame {
                left,
                width,
                curve: Curve::Control,
                stretch: 0.,
                droplet: 0.,
                lift: 1.,
            };
            let [x, w] = frame.tab_line(&slots, 3.).unwrap();
            let center = x + w * 0.5;
            assert!((-0.5..45.).contains(&(center - last)));
            if (35. ..265.).contains(&center) {
                between += 1;
            }
            last = center;
        }
        assert!(between >= 4);
        assert_eq!(last, 275.);
        let snap = Ink::change(
            Some(ink),
            [0., 1.],
            start + Duration::from_secs(1),
            true,
            true,
        );
        assert_eq!(snap.sample(), [0., 1.]);
        assert!(!snap.moving());
    }

    #[test]
    fn tab_line_interpolates_measured_centers_and_includes_both_caps() {
        let frame = MarkerFrame {
            left: 0.5,
            width: 1.,
            curve: Curve::Pill,
            stretch: 0.,
            droplet: 0.,
            lift: 1.,
        };
        let slots = [[0., 60.], [60., 100.]];
        let [left, width] = frame.tab_line(&slots, 3.).unwrap();
        assert!((left + width * 0.5 - 70.).abs() < 0.001);
        assert!((width - 54.2).abs() < 0.001);
        assert_eq!(frame.tab_selection(0), 0.5);
        assert_eq!(frame.tab_selection(1), 0.5);
        assert_eq!(frame.tab_line(&[], 3.), None);
    }

    #[test]
    fn unequal_tabs_keep_the_indicator_and_color_on_the_same_label() {
        use crate::design_system::Appearance;
        let slots = [[0., 60.], [60., 74.], [134., 106.]];
        for theme in [Appearance::Light, Appearance::Dark] {
            let colors = theme.default_palette();
            for (i, [start, width]) in slots.iter().copied().enumerate() {
                let frame = MarkerFrame {
                    left: i as f32,
                    width: 1.,
                    curve: Curve::Pill,
                    stretch: 0.,
                    droplet: 0.,
                    lift: 1.,
                };
                let [x, line] = frame.tab_line(&slots, 3.).unwrap();
                assert!(x >= start && x + line <= start + width);
                assert!((x + line * 0.5 - (start + width * 0.5)).abs() < 0.001);
                assert_eq!(frame.tab_color(i, colors), colors.on_selected);
                assert_eq!(frame.tab_color((i + 1) % 3, colors), colors.secondary_label);
            }
        }
    }

    #[test]
    fn marker_crossing_two_sections_splits_the_highlight() {
        let frame = MarkerFrame {
            left: 84.,
            width: 120.,
            curve: Curve::PanelInset(gpui_kit::px(4.)),
            stretch: 0.,
            droplet: 0.,
            lift: 1.,
        };

        assert!((frame.coverage(4., 120.) - 1. / 3.).abs() < 1e-6);
        assert!((frame.coverage(124., 120.) - 2. / 3.).abs() < 1e-6);
        assert_eq!(frame.coverage(244., 120.), 0.);
    }

    #[test]
    fn marker_width_settles_before_the_position_after_reversal() {
        let start = Instant::now();
        let goal = [0., 86.];
        let home = Ink::change(None, goal, start, false, false);
        let end = [320., 128.];
        let next = Ink::change(Some(home), end, start, false, false);
        let reverse = start + Duration::from_millis(42);
        let frame = Ink::change(Some(next), end, reverse, false, false);
        let back = Ink::change(Some(next), goal, reverse, false, false);
        assert_eq!(frame.sample(), back.sample());
        let fit = Ink::change(Some(back), goal, reverse + MOTION_FAST, false, false);
        assert_eq!(fit.sample()[1], goal[1]);
        assert!(fit.moving());
    }

    #[test]
    fn retarget_preserves_position_and_width() {
        let start = Instant::now();
        let home = Ink::change(None, [0., 38.], start, false, false);
        let end = [220., 68.];
        let last = Ink::change(Some(home), end, start, false, false);
        let mid = start + Duration::from_millis(97);
        let current = Ink::change(Some(last), end, mid, false, false).sample();
        assert!(current[0] > 0. && current[0] < 220.);
        assert!(current[1] > 38. && current[1] < 68.);
        let target = [75., 38.];
        let next = Ink::change(Some(last), target, mid, false, false);
        assert_eq!(next.sample(), current);
        let snap = Ink::change(Some(next), target, mid, true, false);
        assert_eq!(snap.sample(), target);
        assert!(!snap.moving());
    }
}
