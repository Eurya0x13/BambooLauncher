use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{FontWeight, Hsla, Pixels, Styled, px, rgba};
use mlua::{Lua, LuaSerdeExt, Result, Value};
use serde::Deserialize;

use crate::design_system::Curve;

#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Style {
    width: Option<Dimension>,
    height: Option<Dimension>,
    min_width: Option<Length>,
    min_height: Option<Length>,
    max_width: Option<Length>,
    max_height: Option<Length>,
    padding: Option<Length>,
    padding_x: Option<Length>,
    padding_y: Option<Length>,
    gap: Option<Length>,
    radius: Option<Length>,
    border_width: Option<Length>,
    border_color: Option<Color>,
    background: Option<Color>,
    foreground: Option<Color>,
    font_size: Option<Length>,
    line_height: Option<Length>,
    font_weight: Option<Weight>,
    align: Option<Align>,
    justify: Option<Justify>,
    wrap: bool,
    grow: bool,
}

impl Style {
    pub(super) fn from_lua(lua: &Lua, value: Value) -> Result<Self> {
        if value.is_nil() {
            Ok(Self::default())
        } else {
            lua.from_value(value)
        }
    }

    /// Keep padding and type on the editable area. Its frame owns the layout,
    /// background and border so the focus ring can follow the same G2 path.
    pub(super) fn input_parts(&self) -> (Style, Style, Curve, Pixels) {
        let mut frame = self.clone();
        let editor = Style {
            padding: frame.padding.take(),
            padding_x: frame.padding_x.take(),
            padding_y: frame.padding_y.take(),
            foreground: frame.foreground.take(),
            font_size: frame.font_size.take(),
            line_height: frame.line_height.take(),
            font_weight: frame.font_weight.take(),
            ..Self::default()
        };
        let curve = frame
            .radius
            .take()
            .map_or(Curve::Control, |r| Curve::Uniform(px(r.0)));
        let stroke = frame.border_width.map_or(Pixels::ZERO, |width| px(width.0));
        if stroke == Pixels::ZERO {
            frame.border_color = None;
        }
        (frame, editor, curve, stroke)
    }

    pub(super) fn apply<T: Styled + FluentBuilder>(&self, element: T) -> T {
        element
            .when_some(self.width, |el, width| match width {
                Dimension::Pixels(value) => el.w(px(value.0)),
                Dimension::Fill(_) => el.w_full(),
            })
            .when_some(self.height, |el, height| match height {
                Dimension::Pixels(value) => el.h(px(value.0)),
                Dimension::Fill(_) => el.h_full(),
            })
            .when_some(self.min_width, |el, value| el.min_w(px(value.0)))
            .when_some(self.min_height, |el, value| el.min_h(px(value.0)))
            .when_some(self.max_width, |el, value| el.max_w(px(value.0)))
            .when_some(self.max_height, |el, value| el.max_h(px(value.0)))
            .when_some(self.padding, |el, value| el.p(px(value.0)))
            .when_some(self.padding_x, |el, value| el.px(px(value.0)))
            .when_some(self.padding_y, |el, value| el.py(px(value.0)))
            .when_some(self.gap, |el, value| el.gap(px(value.0)))
            .when_some(self.radius, |el, value| el.rounded(px(value.0)))
            .when_some(self.border_width, |el, value| el.border(px(value.0)))
            .when_some(self.border_color, |el, value| el.border_color(value.0))
            .when_some(self.background, |el, value| el.bg(value.0))
            .when_some(self.foreground, |el, value| el.text_color(value.0))
            .when_some(self.font_size, |el, value| el.text_size(px(value.0)))
            .when_some(self.line_height, |el, value| el.line_height(px(value.0)))
            .when_some(self.font_weight, |el, weight| el.font_weight(weight.into()))
            .when_some(self.align, |el, align| match align {
                Align::Start => el.items_start(),
                Align::Center => el.items_center(),
                Align::End => el.items_end(),
                Align::Stretch => el.items_stretch(),
            })
            .when_some(self.justify, |el, justify| match justify {
                Justify::Start => el.justify_start(),
                Justify::Center => el.justify_center(),
                Justify::End => el.justify_end(),
                Justify::Between => el.justify_between(),
            })
            .when(self.wrap, |el| el.flex_wrap())
            .when(self.grow, |el| el.flex_grow(1.))
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "f32")]
struct Length(f32);

impl TryFrom<f32> for Length {
    type Error = &'static str;

    fn try_from(value: f32) -> std::result::Result<Self, Self::Error> {
        if value.is_finite() && value >= 0. {
            Ok(Self(value))
        } else {
            Err("expected a finite, non-negative length")
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Dimension {
    Pixels(Length),
    Fill(Fill),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Fill {
    Fill,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct Color(pub(super) Hsla);

impl TryFrom<String> for Color {
    type Error = &'static str;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        const ERROR: &str = "expected a color in #RRGGBB or #RRGGBBAA format";
        let hex = value.strip_prefix('#').ok_or(ERROR)?;
        let channels = u32::from_str_radix(hex, 16).map_err(|_| ERROR)?;

        match hex.len() {
            6 => Ok(Self(rgba((channels << 8) | 255).into())),
            8 => Ok(Self(rgba(channels).into())),
            _ => Err(ERROR),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Justify {
    Start,
    Center,
    End,
    Between,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Weight {
    Normal,
    Medium,
    Semibold,
    Bold,
}

impl From<Weight> for FontWeight {
    fn from(weight: Weight) -> Self {
        match weight {
            Weight::Normal => Self::NORMAL,
            Weight::Medium => Self::MEDIUM,
            Weight::Semibold => Self::SEMIBOLD,
            Weight::Bold => Self::BOLD,
        }
    }
}
