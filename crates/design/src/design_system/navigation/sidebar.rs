// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiSidebar and MochiNavigationRail adapted to GPUI's fixed button targets.
use super::MarkerFrame;
use crate::design_system::{Button, ButtonMotion, selection_amount, smooth, tokens::*};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, Hsla, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};

/// Window units. Keep both the button and the moving marker in content coordinates.
#[derive(Clone, Copy)]
pub struct SidebarLayout {
    pub inset: f32,
    pub row: f32,
    pub gap: f32,
    pub height: f32,
    pub margin: f32,
    pub header: f32,
    pub toggle: f32,
    full: bool,
    pub(super) scale: f32,
    pub(super) width: f32,
}

impl SidebarLayout {
    /// A pre-rendered avatar cannot resize inside the paint callback. Reserve its
    /// labelled size even before selection so it stays within the icon slot.
    pub fn artwork_size(self, side: f32) -> f32 {
        if self.full {
            side * self.scale
        } else {
            RailLabel::layout(self.row, side * self.scale, self.scale, 1.).side
        }
    }

    pub fn face(self, [top, height]: [f32; 2]) -> [f32; 2] {
        let inset = if self.full {
            ((height - logical::METRIC_SIDEBAR_ROW * self.scale) * 0.5).max(0.)
        } else {
            logical::SPACE_MICRO * self.scale
        };
        [top + inset, height - inset * 2.]
    }

    pub fn new(full: bool, compact: bool, scale: f32, viewport: f32, count: usize) -> Self {
        let min = logical::CONTROL_TOUCH_MIN_TARGET.max(logical::METRIC_SIDEBAR_TOUCH_ROW);
        let width = if full {
            logical::METRIC_SIDEBAR
        } else {
            logical::METRIC_SIDEBAR_RAIL
        };
        let inset = if full {
            logical::SPACE_COMPACT
        } else {
            logical::SPACE_S1
        };
        let width = (width * scale).max(min);
        let inset = (inset * scale).min((width - min) * 0.5);
        let toggle = (logical::METRIC_SIDEBAR_ROW * scale).max(min);
        let brand = logical::METRIC_SIDEBAR_HEAD * scale;
        let header = if compact {
            0.
        } else if full {
            brand.max(toggle)
        } else {
            brand + toggle
        };
        let n = count.max(1) as f32;
        let spare = (viewport - header - n * min).max(0.);
        let gap = (logical::SPACE_MICRO * scale).min(spare / n);
        let margin = (logical::SPACE_S2 * scale).min(((spare - n * gap) * 0.5).max(0.));
        let ideal = logical::METRIC_SIDEBAR_TILE;
        let available = (viewport - header - 2. * margin) / n - gap;
        let row = if full {
            toggle
        } else {
            (ideal * scale).min(available).max(min)
        };
        let height = viewport.max(header + 2. * margin + n * (row + gap));
        Self {
            inset,
            row,
            gap,
            height,
            margin,
            header,
            toggle,
            full,
            scale,
            width: width - inset * 2.,
        }
    }
}

/// Accessible name stays complete when the visible title is abbreviated or clipped.
pub struct SidebarRow {
    pub id: ElementId,
    pub label: SharedString,
    pub short_label: Option<SharedString>,
    pub title: Option<AnyElement>,
    pub detail: Option<AnyElement>,
    pub bounds: [f32; 2],
    pub selected: bool,
    /// The moving indicator owns press feedback for drag-selectable pages.
    pub rail_page: bool,
    pub icon_size: f32,
}

impl SidebarRow {
    pub fn button(
        self,
        layout: SidebarLayout,
        marker: &MarkerFrame,
        colors: Palette,
        window: &mut Window,
        cx: &mut App,
        leading: impl FnOnce(ButtonMotion, Hsla, f32) -> AnyElement + 'static,
    ) -> Button {
        let [top, height] = layout.face(self.bounds);
        let inset = (self.bounds[1] - height) * 0.5;
        let SidebarLayout {
            scale, full, width, ..
        } = layout;
        let reduced = cx.reduce_motion();
        let cover = marker.coverage(top, height);
        let ink = colors.text_muted.blend(colors.accent_ink.opacity(cover));
        // Selection belongs to the destination, never to a row crossed by the indicator.
        let progress = if full {
            0.
        } else {
            selection_amount(self.id.clone(), self.selected, window, cx)
        };
        let rail = RailLabel::layout(self.bounds[1], self.icon_size * scale, scale, progress);
        marker
            .sidebar_button(
                self.id,
                self.label.clone(),
                [top, height],
                inset,
                self.selected,
                self.rail_page,
                colors,
                move |mut motion, muted| {
                    if reduced {
                        motion.icon_depth = 0.;
                        motion.icon_hover = 0.;
                    }
                    let icon = div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(rail.side))
                        .child(leading(motion, ink, rail.side));
                    let content = div().flex().items_center().w(px(width)).h(px(height));
                    if !full {
                        return content
                            .relative()
                            .overflow_hidden()
                            .justify_center()
                            .child(icon.relative().top(px(-rail.lift)))
                            .children((rail.alpha > 0.).then(|| {
                                div()
                                    .absolute()
                                    .left(SPACE_S1 * scale)
                                    .right(SPACE_S1 * scale)
                                    .top(px(rail.top - inset))
                                    .text_center()
                                    .truncate()
                                    .text_size(TEXT_MICRO.size * scale)
                                    .line_height(TEXT_MICRO.line_height * scale)
                                    .font_weight(FontWeight::MEDIUM)
                                    .opacity(rail.alpha)
                                    .child(self.short_label.unwrap_or(self.label))
                            }));
                    }
                    content
                        .px(METRIC_SIDEBAR_PADDING * scale)
                        .gap(SPACE_S3 * scale)
                        .child(icon)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(SPACE_S1 * scale)
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_size(TEXT_ACTION.size * scale)
                                        .line_height(TEXT_ACTION.line_height * scale)
                                        .font_weight(if self.selected {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .child(
                                            self.title
                                                .unwrap_or_else(|| self.label.into_any_element()),
                                        ),
                                )
                                .children(self.detail.map(|detail| {
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_size(TEXT_CAPTION.size * scale)
                                        .line_height(TEXT_CAPTION.line_height * scale)
                                        .text_color(muted)
                                        .child(detail)
                                })),
                        )
                },
            )
            .full_width()
    }
}

/// MochiNavigationRail selectedLabelOnly. Only the two destinations changing state
/// reveal a label, even when the moving marker crosses other rows.
#[derive(Clone, Copy)]
struct RailLabel {
    lift: f32,
    top: f32,
    alpha: f32,
    side: f32,
}

impl RailLabel {
    fn layout(height: f32, side: f32, scale: f32, progress: f32) -> Self {
        let line = f32::from(TEXT_MICRO.line_height) * scale;
        let inset = logical::SPACE_MICRO * scale;
        let room = height - line - inset * 2.;
        let minimum = f32::from(ICON_SMALL) * scale;
        let t = if room < minimum {
            0.
        } else {
            progress.clamp(0., 1.)
        };
        let gap = (room - side).clamp(0., logical::SPACE_S1 * scale);
        let side = side + (room - side).min(0.) * t;
        let lift = (line + gap) * 0.5 * t;
        let top = (height + side + gap - line) * 0.5 - logical::SPACE_S2 * scale * (1. - t);
        let fade = ((t - 0.35) / 0.65).clamp(0., 1.);
        Self {
            lift,
            top,
            alpha: smooth(fade),
            side,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_rail_spends_spacing_before_scrolling_and_keeps_touch_targets() {
        for scale in [0.7, 0.875, 1., 1.5] {
            for n in [6, 7] {
                for viewport in [300., 336., 360., 480.] {
                    let rail = SidebarLayout::new(false, true, scale, viewport, n);
                    assert!(rail.width >= 48. && rail.row >= 48.);
                    let used = 2. * rail.margin + n as f32 * (rail.row + rail.gap);
                    assert!(used <= rail.height + 0.001);
                    assert!((rail.height - viewport.max(48. * n as f32)).abs() < 0.001);
                }
            }
        }
        let full = SidebarLayout::new(true, false, 1., 680., 8);
        assert_eq!(full.face([0., full.row]), [2., 44.]);
        assert_eq!((full.inset, full.width), (10., 212.));
        let rail = SidebarLayout::new(false, false, 1., 900., 8);
        assert_eq!(rail.header, 96.);
        assert_eq!(rail.face([0., rail.row]), [2., 60.]);
    }

    #[test]
    fn caption_emerges_from_behind_icon_and_reverses_without_restarting() {
        use crate::design_system::Spring;
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let sample = |t| RailLabel::layout(64., 24., 1., t);
        let incoming = Spring::rest(0., start).aim(1., start, MOTION_FAST);
        let at = start + MOTION_FAST / 4;
        let mid = sample(incoming.position(at));
        assert!(mid.alpha > 0. && mid.alpha < 1.);
        assert!(mid.top < sample(1.).top && mid.lift < sample(1.).lift);
        let back = incoming.aim(0., at, MOTION_FAST);
        assert_eq!(sample(back.position(at)).alpha, mid.alpha);
        assert!(!back.moving(at + MOTION_FAST));
        assert_eq!(sample(back.position(at + MOTION_FAST)).lift, 0.);
        let snap = back.aim(1., at, Duration::ZERO);
        assert!(!snap.moving(at));
        assert_eq!(sample(snap.position(at)).alpha, 1.);
    }

    #[test]
    fn selected_caption_fits_without_resizing_the_hit_area() {
        for scale in [0.875, 1., 1.2] {
            for (height, side) in [(40., 20.), (48., 36.), (40., 24.)] {
                let h = height * scale;
                let side = side * scale;
                let off = RailLabel::layout(h, side, scale, 0.);
                assert_eq!((off.lift, off.alpha, off.side), (0., 0., side));
                let on = RailLabel::layout(h, side, scale, 1.);
                let bottom = on.top + f32::from(TEXT_MICRO.line_height) * scale;
                let top = (h - on.side) * 0.5 - on.lift;
                assert!((top - (h - bottom)).abs() < 0.001);
                assert!(top >= 0. && top + on.side <= on.top + 0.001);
                assert_eq!(on.alpha, 1.);
            }
        }
        assert_eq!(RailLabel::layout(26., 20., 1., 1.).alpha, 0.);
    }
}
