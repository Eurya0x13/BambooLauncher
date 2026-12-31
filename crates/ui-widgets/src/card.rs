//! Card surfaces and hit regions. The caller supplies the artwork and owns selection.
pub mod choice;

use crate::design_system::{
    Button, ButtonMotion, Continuous as _, Curve, ICON_HOVER_MS, IconName, action_glyph, palette,
    sized_icon, tokens::*,
};
use crate::staging::{stage_hover, units};
use crate::{column, glyph, row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, FontWeight, Hsla, IntoElement, ParentElement as _, Pixels,
    SharedString, Styled as _, div, px, rgb,
};

/// Leave wheel events and occlusion to the owner of the scroll viewport.
pub fn surface(element: Div, colors: Palette) -> Div {
    element
        .bg(colors.surface)
        .g2(Curve::Panel)
        .rounded(RADIUS_PANEL)
}

pub fn floating(compact: bool, cx: &App) -> Div {
    let body = surface(column().flex_shrink_0(), palette(cx));

    if compact {
        body.px(ui_length(SPACE_S3))
            .py(ui_length(SPACE_S2))
            .gap(ui_length(SPACE_S2))
    } else {
        body.p(ui_length(SPACE_S4)).gap(ui_length(SPACE_S4))
    }
}

/// A measured artwork tile. Its focus ring follows the visible face, not raised artwork.
#[derive(Clone, Copy)]
pub struct Card {
    width: Pixels,
    height: Pixels,
    curve: Curve,
}

impl Card {
    pub fn new(width: Pixels, height: Pixels, radius: Pixels) -> Self {
        Self {
            width,
            height,
            curve: Curve::Uniform(radius),
        }
    }

    /// Feedback darkens or lightens the whole tile. The check alone marks a selection.
    fn wash(self, checked: bool, f: ButtonMotion, colors: Palette) -> Div {
        let hover = f.hover.max(f.depth).clamp(0., 1.);
        let rest = if checked { 0.06 } else { 0. };

        div()
            .absolute()
            .inset_0()
            .bg(colors.text.opacity(rest + 0.04 * hover))
            .g2(self.curve)
    }

    /// Transparent artwork keeps the same pointer target and keyboard focus as a tile.
    pub fn artwork(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        selected: bool,
        layers: impl FnOnce(Div, ButtonMotion) -> Div + 'static,
    ) -> Button {
        Button::animated(id, label, MOTION_SETTLE.as_millis() as u64, move |f| {
            layers(div().relative().w(self.width).h(self.height), f)
        })
        .full_width()
        .focus_inside(self.curve)
        .selected_in_content(selected)
    }

    /// A tile with artwork over its face and an optional check box.
    pub fn selectable(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        checked: bool,
        scene: Div,
        mark: Option<Div>,
        cx: &App,
    ) -> Button {
        let colors = palette(cx);

        Button::animated(id, label, 220, move |f| {
            let wash = self.wash(checked, f, colors);
            div()
                .relative()
                .w_full()
                .h(self.height)
                .child(scene)
                .child(wash)
                .children(mark)
        })
        .focus_inside(self.curve)
    }
}

/// Text colors over paper or over the selected landscape.
#[derive(Clone, Copy)]
pub struct Ink {
    pub text: Hsla,
    pub dim: Hsla,
    pub accent: Hsla,
    pub star: Hsla,
    pub hover: Hsla,
}

impl Ink {
    pub fn new(selected: Option<Hsla>, dark: bool, c: Palette) -> Self {
        let gold = |night: bool| rgb(if night { 0xe8a036 } else { 0xa5671a }).into();

        match selected {
            Some(text) => Self {
                text,
                dim: text.opacity(0.82),
                accent: text,
                // The selected landscape is dark by day and bright at night.
                star: gold(!dark),
                hover: text.opacity(0.16),
            },
            None => Self {
                text: c.text,
                dim: c.text_muted,
                accent: c.accent_ink,
                star: gold(dark),
                hover: c.surface_hover,
            },
        }
    }

    pub fn link(
        self,
        icon: IconName,
        label: String,
        scale: f32,
    ) -> Accessory<impl FnOnce(ButtonMotion) -> Div> {
        let face = move |f: ButtonMotion| {
            row()
                .flex_none()
                .gap(SPACE_S1 * scale)
                .whitespace_nowrap()
                .text_color(self.accent)
                .when(f.tint > 0., |el| el.underline())
                .child(glyph(icon, f32::from(ICON_COMPACT) * scale, 0., 1.))
                .child(
                    TEXT_LABEL
                        .label(div(), label)
                        .font_weight(FontWeight::SEMIBOLD),
                )
        };

        Accessory {
            paint: face,
            chip: false,
        }
    }

    pub fn count(
        self,
        icon: IconName,
        label: Option<&'static str>,
        count: String,
        scale: f32,
    ) -> Accessory<impl FnOnce(ButtonMotion) -> Div> {
        let face = move |f: ButtonMotion| {
            row()
                .h(METRIC_AVATAR_SMALL * scale)
                .px(SPACE_S1 * scale)
                .gap(SPACE_S1 * scale)
                .whitespace_nowrap()
                .text_color(self.dim.blend(self.accent.opacity(f.tint)))
                .bg(self.hover.opacity(f.tint))
                .g2(Curve::Chip)
                .child(action_glyph(icon, ICON_SMALL * scale, f))
                .children(label.map(|label| TEXT_LABEL.label(div(), label)))
                .child(
                    TEXT_LABEL
                        .label(div(), count)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(self.text),
                )
        };
        Accessory {
            paint: face,
            chip: true,
        }
    }

    pub fn icon_button(
        self,
        id: impl Into<ElementId>,
        title: &'static str,
        icon: IconName,
        scale: f32,
    ) -> Button {
        Button::animated(id, title, ICON_HOVER_MS, move |f| {
            row()
                .size(METRIC_TILE_ART * scale)
                .justify_center()
                .text_color(self.dim.blend(self.accent.opacity(f.tint)))
                .bg(self.hover.opacity(f.tint))
                .g2(Curve::Control)
                .child(if matches!(icon, IconName::Info) {
                    glyph(icon, logical::ICON_INLINE * scale, 0., 1. - f.depth * 0.12)
                } else {
                    action_glyph(icon, ICON_INLINE * scale, f)
                })
        })
        .touch_target()
        .focus_inside(Curve::Control)
    }
}

/// A strip may collapse to portraits while keeping the full accessible name on the button.
pub struct Portrait {
    pub width: f32,
    pub height: f32,
    pub compact: bool,
    pub portrait_only: bool,
    pub active: bool,
    pub current: bool,
}

impl Portrait {
    pub fn button(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        avatar: impl IntoElement + 'static,
        name: impl Into<SharedString>,
        kind: &'static str,
        cx: &App,
    ) -> Button {
        let c = palette(cx);
        let name = name.into();
        let active = self.active;
        let current = self.current;
        let portraits = self.portrait_only;
        Button::animated(id, label, 200, move |f| {
            let rest = if active {
                c.surface_selected
            } else {
                c.surface_raised
            };

            row()
                .relative()
                .top(px(f.depth))
                .w(units(self.width))
                .h(units(self.height))
                .when_else(
                    portraits,
                    |row| row.justify_center().gap_0(),
                    |row| row.px(ui_length(SPACE_S3)).gap(ui_length(SPACE_S2)),
                )
                .bg(if active && !self.compact {
                    rest
                } else {
                    rest.blend(stage_hover(c, f.hover))
                })
                .g2(Curve::Panel)
                .child(div().flex_shrink_0().child(avatar))
                .when(!portraits, |body| {
                    body.child(
                        column()
                            .gap_0()
                            .flex_1()
                            .min_w_0()
                            .child(
                                TEXT_BODY
                                    .label(div().truncate(), name)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                TEXT_CAPTION.label(div().truncate().text_color(c.text_muted), kind),
                            ),
                    )
                })
                .children((current && !portraits).then(|| {
                    div()
                        .flex_shrink_0()
                        .text_color(c.accent_ink)
                        .child(sized_icon(IconName::Check, ICON_SMALL))
                }))
        })
        .selected_in_content(active)
    }
}

/// Multi-select cards display the same information but expose only the selection target.
pub struct Accessory<F> {
    paint: F,
    chip: bool,
}

impl<F: FnOnce(ButtonMotion) -> Div + 'static> Accessory<F> {
    pub fn passive(self) -> AnyElement {
        (self.paint)(ButtonMotion::default()).into_any_element()
    }

    pub fn button(self, id: impl Into<ElementId>, title: String) -> Button {
        let duration = if self.chip { ICON_HOVER_MS } else { 160 };
        let button = Button::animated(id, title, duration, self.paint);
        if self.chip {
            button.focus_inside(Curve::Chip)
        } else {
            button
        }
    }
}
