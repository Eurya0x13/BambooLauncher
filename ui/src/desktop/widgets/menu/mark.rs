//! Leading artwork keeps a constant slot as the pointer or finger moves.
use super::*;
use crate::design_system::{ButtonMotion, action_glyph};
use crate::desktop::catalog::{Loader, VersionKind, loader_icon};
use crate::desktop::widgets::picture;

#[derive(Clone, Copy)]
pub(in crate::desktop) enum Mark {
    Glyph(IconName),
    Picture(&'static str),
}

impl Mark {
    pub(in crate::desktop) fn loader(loader: Option<Loader>) -> Self {
        match loader {
            None => Self::Glyph(IconName::Layers),
            Some(Loader::Vanilla) => Self::Picture(VersionKind::Release.icon()),
            Some(Loader::OptiFine) => Self::Glyph(IconName::Sun),
            Some(Loader::LiteLoader) => Self::Glyph(IconName::Feather),
            Some(loader) => {
                loader_icon(loader).map_or(Self::Glyph(IconName::Package), Self::Picture)
            }
        }
    }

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
