//! Button families with fixed hit targets. Pages supply the action and stable identity.
pub mod primary;
pub mod sheet;
pub mod steps;

use crate::design_system::{
    Button, ButtonMotion, ButtonState, ButtonVariant, Continuous as _, Curve, ICON_HOVER_DEGREES,
    ICON_HOVER_MS, IconName, action_glyph, tokens::*,
};
use crate::{column, glyph, menu, row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Div, ElementId, FontWeight, IntoElement, ParentElement as _, Pixels, Styled as _, div, px,
};

pub fn panel_action(
    id: impl Into<ElementId>,
    label: &'static str,
    icon: Option<IconName>,
    variant: ButtonVariant,
    ready: bool,
) -> Button {
    let button = match icon {
        Some(glyph) => Button::labeled_icon(id, label, glyph),
        None => Button::new(id, label),
    };
    button
        .tile()
        .variant(variant)
        .state(ButtonState::disabled_if(!ready))
}

/// Keep short actions at their intrinsic width. Only actions wider than the
/// remaining equal share need to give up space. A tighter row must scroll.
pub(crate) fn fit_action_widths<const N: usize>(widths: [f32; N], available: f32) -> [f32; N] {
    let minimum = f32::from(CONTROL_MIN_TARGET);
    let widths = widths.map(|width| width.max(minimum));
    if widths.iter().sum::<f32>() <= available {
        return widths;
    }

    let mut ordered = widths;
    ordered.sort_unstable_by(f32::total_cmp);
    let mut remaining = available;
    for (index, width) in ordered.into_iter().enumerate() {
        let share = (remaining / (N - index) as f32).max(minimum);
        if width > share {
            return widths.map(|width| width.min(share));
        }
        remaining -= width;
    }
    widths
}

pub fn favorite_icon(active: bool) -> IconName {
    if active {
        IconName::StarFill
    } else {
        IconName::Star
    }
}

pub fn shortcut(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    active: bool,
    scale: f32,
    colors: Palette,
) -> Button {
    Button::animated(id, label, ICON_HOVER_MS, move |f: ButtonMotion| {
        let ink = if active {
            colors.accent_ink
        } else {
            colors.text
        };
        let height = METRIC_SHORTCUT_ROW - (SPACE_S1 + STROKE_DIVIDER) * 2.;

        column()
            .w_full()
            .h(height * scale)
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .gap(SPACE_MICRO * scale)
            .bg(colors.surface_selected.opacity(f.tint))
            .g2(Curve::Control)
            .text_color(ink)
            .child(action_glyph(icon, ICON_MEDIUM * scale, f))
            .child(TEXT_LABEL.label(div(), label))
    })
    .full_width()
    .focus_inside(Curve::Control)
}

/// Header tools and recent-instance links share the same press and release feedback.
fn tool_surface(c: Palette, f: ButtonMotion, active: bool) -> Div {
    let color = if active { c.accent_ink } else { c.text };
    let base = if active {
        c.surface_selected
    } else {
        c.surface_hover.opacity(f.hover)
    };

    row()
        .relative()
        .justify_center()
        .text_color(color.blend(c.accent_ink.opacity(f.hover)))
        .bg(base.blend(c.surface_pressed.opacity(f.depth.max(0.))))
        .g2(Curve::Control)
}

/// Motion is chosen by the tool's role, independent of its element ID.
#[derive(Clone, Copy)]
pub enum Tool {
    Standard,
    Settings,
    Theme { turn: f32 },
    Scene,
}

impl Tool {
    pub fn button(
        self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
        side: f32,
        active: bool,
        colors: Palette,
    ) -> Button {
        let (rotation, duration) = match self {
            Self::Settings => (50., 400),
            _ => (ICON_HOVER_DEGREES, ICON_HOVER_MS),
        };
        let glyph_size = match self {
            Self::Scene => logical::ICON_SMALL,
            _ => 19.,
        };
        let turn = match self {
            Self::Theme { turn } => turn,
            _ => 1.,
        };

        Button::animated(id, label, duration, move |f| {
            tool_surface(colors, f, active).size(px(side)).child(
                div().relative().top(px(f.icon_depth)).child(glyph(
                    icon,
                    glyph_size,
                    rotation * f.icon_hover * turn - 68. * (1. - turn),
                    (0.5 + 0.5 * turn) * f.icon_scale(),
                )),
            )
        })
        .selected_in_content(active)
        .layout_scale((side / f32::from(BUTTON_MEDIUM)).min(1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_actions_keep_their_width_when_long_labels_share_a_narrow_row() {
        let natural = [137., 40., 192., 64.];
        assert_eq!(fit_action_widths(natural, 500.), natural);
        assert_eq!(fit_action_widths(natural, 305.), [100.5, 40., 100.5, 64.]);
        assert_eq!(fit_action_widths(natural, 208.), [56., 40., 56., 56.]);
        assert_eq!(
            fit_action_widths(natural, 0.),
            [f32::from(CONTROL_MIN_TARGET); 4]
        );
        assert_eq!(fit_action_widths([], 0.), [0_f32; 0]);
    }
}
