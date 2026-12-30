//! Leading artwork keeps a constant slot as the pointer or finger moves.
use super::*;
use crate::design_system::{ButtonMotion, action_glyph};
use crate::picture;

#[derive(Clone, Copy)]
pub enum Mark {
    Glyph(IconName),
    Picture(&'static str),
}

impl Mark {
    pub(super) fn paint(self, side: Pixels, motion: ButtonMotion) -> Div {
        let t = motion.icon_hover;
        let scale = motion.icon_scale();
        let artwork = match self {
            Self::Picture(path) => {
                picture(path, side * ((1. + t * 0.1) * scale)).into_any_element()
            }
            Self::Glyph(name) => action_glyph(name, side, motion),
        };

        row()
            .flex_none()
            .size(side)
            .justify_center()
            .relative()
            .top(-SPACE_MICRO * t)
            .child(artwork)
    }
}
