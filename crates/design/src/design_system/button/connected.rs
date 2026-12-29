// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiButtonGroup for two permanently connected actions.
use super::*;
use crate::design_system::{ButtonFace, tokens::METRIC_SPLIT_DIVIDER};
#[cfg(test)]
use gpui_kit::px;

#[derive(IntoElement)]
struct Connected {
    id: ElementId,
    leading: Button,
    trailing: Button,
}

impl Button {
    /// A shared tonal surface with two stationary, independently focusable actions.
    pub fn connected(id: impl Into<ElementId>, leading: Self, trailing: Self) -> impl IntoElement {
        Connected {
            id: id.into(),
            leading,
            trailing,
        }
    }

    fn joined(mut self, edge: Curve, face: ButtonFace) -> Self {
        self.joined = Some((edge, face));
        self.variant(ButtonVariant::Ghost).focus_inside(edge)
    }
}

impl RenderOnce for Connected {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let reduce = cx.reduce_motion();
        let (motion, observer) = super::super::press::button_feedback(
            self.id,
            super::super::tokens::MOTION_FAST,
            reduce,
            !reduce,
            false,
            None,
            window,
            cx,
        );
        let face = motion.button_face(f32::from(window.rem_size()) / 16.);
        let surface = face.place(
            div().bg(colors.secondary_container).g2(Curve::Control),
            Pixels::ZERO,
        );
        let divider = div()
            .relative()
            .left(face.offset.x)
            .top(face.offset.y)
            .w(STROKE_DIVIDER)
            .h(ui_length(METRIC_SPLIT_DIVIDER))
            .bg(colors.text.opacity(0.24));
        div()
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .child(surface)
            .child(observer)
            .child(self.leading.joined(Curve::Left, face))
            .child(divider)
            .child(self.trailing.joined(Curve::Right, face))
    }
}

/// Expand only the outer edge, keeping the two state layers flush at the divider.
pub(super) fn half(mut face: ButtonFace, edge: Curve) -> ButtonFace {
    face.outset.x *= 0.5;
    face.offset.x += if matches!(edge, Curve::Left) {
        -face.outset.x
    } else {
        face.outset.x
    };
    face
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_inner_edges_follow_the_divider() {
        let face = ButtonFace {
            offset: point(px(3.), px(-2.)),
            outset: point(px(6.), px(1.)),
            scale: 1.08,
        };
        let left = half(face, Curve::Left);
        let right = half(face, Curve::Right);
        assert_eq!(left.offset.x + left.outset.x, face.offset.x);
        assert_eq!(right.offset.x - right.outset.x, face.offset.x);
        assert_eq!(
            right.offset.x + right.outset.x,
            face.offset.x + face.outset.x
        );
    }
}
