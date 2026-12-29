//! Select fields share selection entities and dispatch. Width depends on the surrounding row.
mod picker;

use super::SettingRow;
use crate::design_system::{ButtonState, Choice, SelectFieldState, tokens::*};
use crate::menu;
use crate::staging::{choose, line_width, units};
use gpui_kit::{
    AnyElement, App, Div, Entity, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, component::tooltip::Tooltip, div, prelude::FluentBuilder as _, px,
    relative,
};

enum Placement {
    Trailing(Option<f32>),
    Row {
        room: f32,
        title: &'static str,
        hint: &'static str,
    },
    Full,
}

#[derive(IntoElement)]
pub struct Select {
    id: &'static str,
    placement: Placement,
    value: SharedString,
    options: Vec<SharedString>,
    style: picker::Style,
    menu: Box<dyn FnOnce(Pixels, picker::Frame, picker::Style, &App) -> Div>,
}

// A missing selection must not put a checkmark next to the first option.
// Some(None) is a real selection for settings that inherit a global value.
fn menu_selection<T: Clone>(
    items: &[Choice<T>],
    current: Option<T>,
    width: Pixels,
) -> Option<(T, menu::Presentation<T>)> {
    let first = items.first()?;
    Some(match current {
        Some(value) => (value, menu::Presentation::Field(width)),
        None => (first.value.clone(), menu::Presentation::Unselected),
    })
}

impl Select {
    pub fn control<T: Clone + PartialEq + 'static>(
        id: &'static str,
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        state: &Entity<SelectFieldState<T>>,
        cx: &App,
    ) -> Self {
        let mut control = Self::selection(id, label, state, state.read(cx).choices(), cx);
        control.placement = Placement::Full;
        if state.read(cx).selected_value().is_none() {
            control.value = placeholder.into();
        }
        control
    }

    pub fn selection<T: Clone + PartialEq + 'static>(
        id: &'static str,
        label: impl Into<SharedString>,
        field: &Entity<SelectFieldState<T>>,
        choices: impl AsRef<[Choice<T>]> + 'static,
        cx: &App,
    ) -> Self {
        let current = field.read(cx).selected_value().cloned();
        let value = choices
            .as_ref()
            .iter()
            .find(|item| Some(&item.value) == current.as_ref())
            .map_or_else(|| tr!("请选择").into(), Choice::text);
        let field = field.clone();
        let focus = field.focus_handle(cx);
        let mut picker = Self::new(
            id,
            label.into(),
            value,
            choices,
            current,
            move |value, window, cx| choose(&field, value, window, cx),
        );
        picker.style.focus = Some(focus);
        picker
    }

    pub fn inherited(mut self, summary: Option<&str>) -> Self {
        self.style.inherited = true;
        if let Some(summary) = summary {
            self.value = summary.to_owned().into();
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.style.disabled = disabled;
        self
    }

    pub fn row<T: Clone + PartialEq + 'static>(
        width: f32,
        id: &'static str,
        title: &'static str,
        hint: &'static str,
        state: &Entity<SelectFieldState<T>>,
        items: impl AsRef<[Choice<T>]> + 'static,
        cx: &App,
    ) -> AnyElement {
        let mut picker = Self::selection(id, title, state, items, cx);
        picker.placement = Placement::Row {
            room: width,
            title,
            hint,
        };
        picker.into_any_element()
    }

    pub fn picker<T: Clone + PartialEq + 'static>(
        width: impl Into<Option<f32>>,
        id: &'static str,
        title: &'static str,
        value: SharedString,
        items: impl AsRef<[Choice<T>]> + 'static,
        current: T,
        choose: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        let mut picker = Self::new(id, title.into(), value, items, Some(current), choose);
        picker.placement = Placement::Trailing(width.into());
        picker
    }

    fn new<T: Clone + PartialEq + 'static>(
        id: &'static str,
        title: SharedString,
        value: SharedString,
        items: impl AsRef<[Choice<T>]> + 'static,
        current: Option<T>,
        choose: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            placement: Placement::Trailing(None),
            value,
            style: picker::Style::default(),
            options: items.as_ref().iter().map(Choice::text).collect(),
            menu: Box::new(move |width, labels, mut style, cx| {
                let selection =
                    menu_selection(items.as_ref(), current, width).filter(|_| !style.disabled);
                style.disabled = selection.is_none();
                let face = picker::face(id, title.clone(), labels, style, cx);
                let container = div().min_w_0();
                let Some((current, presentation)) = selection else {
                    return container.child(face(false, 1.).state(ButtonState::Disabled));
                };
                container.child(menu::attach_picker(
                    id,
                    face,
                    title,
                    items,
                    current,
                    presentation,
                    choose,
                ))
            }),
        }
    }
}

/// Wrap the picker below its title when the visible text needs more room.
fn inline_width(room: f32, compact: bool, required: f32) -> Option<f32> {
    use logical::*;

    let (threshold, limit) = if compact {
        (
            BREAKPOINT_SETTINGS_CHOICE_COMPACT,
            (room * 0.54).clamp(
                METRIC_SETTINGS_CHOICE_COMPACT_MIN,
                METRIC_SETTINGS_CHOICE_COMPACT_MAX,
            ),
        )
    } else {
        (
            BREAKPOINT_SETTINGS_CHOICE,
            (room * 0.45).clamp(METRIC_SETTINGS_CHOICE_MIN, METRIC_SETTINGS_CHOICE_MAX),
        )
    };
    (room >= threshold && required <= limit).then_some(required)
}

// Snap the whole trigger outwards. Rounding the label alone leaves a
// fractional chevron inset that can cost the last glyph after layout.
fn trigger_width(text: f32, scale: f32, density: f32) -> f32 {
    let width = text + f32::from(picker::padding()) * scale;
    (width * density).ceil() / density / scale
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        let labels = picker::Labels::frame(self.id, self.value.clone(), window, cx);
        let measure =
            |label: &str| line_width(label, TEXT_SETTINGS_BODY.size * scale, &style, window);
        let required = |width: f32| trigger_width(width, scale, window.scale_factor());
        let longest = self
            .options
            .iter()
            .chain(std::iter::once(&self.value))
            .map(|text| line_width(text, TEXT_MENU_ITEM.size * scale, &style, window))
            .fold(0., f32::max);
        let (room, available) = match self.placement {
            Placement::Row { room, .. } => (room, room),
            Placement::Trailing(Some(room)) => (room, room * 0.54),
            Placement::Trailing(None) | Placement::Full => (f32::INFINITY, f32::INFINITY),
        };
        let visible = labels.width(|label| required(measure(label)).min(available));
        let width = units(visible);
        let trigger = width.to_pixels(window.rem_size());
        // Reserve menu insets, gap and check mark. Do not extend beyond the card.
        let limit = px(room * scale);
        let popup = (px(longest.ceil()) + menu::choice_padding() * scale)
            .min(limit)
            .max(trigger);
        let limit = available.is_finite().then(|| {
            (units(available).to_pixels(window.rem_size()) - picker::padding() * scale)
                .max(Pixels::ZERO)
        });
        let frame = picker::Frame::new(labels, window.rem_size(), limit);
        let menu = (self.menu)(popup, frame, self.style, cx);
        let tooltip = required(measure(&self.value)) > available
            || (!available.is_finite() && self.value.chars().count() > 20);
        let menu = menu.w_full().when(tooltip, |menu| {
            let value = self.value;
            div()
                .child(
                    menu.id(SharedString::from(format!("{}-value", self.id)))
                        .tooltip(move |window, cx| Tooltip::new(value.clone()).build(window, cx)),
                )
                .w_full()
        });

        let (title, hint) = match self.placement {
            Placement::Full => return menu,
            Placement::Trailing(_) => return menu.w(width).max_w(relative(0.54)).flex_shrink_0(),
            Placement::Row { title, hint, .. } => (title, hint),
        };
        let menu = menu.w(width).flex_shrink_0();
        if inline_width(room, compact_window(window), visible).is_some() {
            SettingRow::control(title, hint, menu, cx)
        } else {
            let trailing = crate::row().w_full().justify_end().child(menu);
            SettingRow::stacked(title, hint, trailing, cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_labels_keep_their_last_glyph_after_pixel_snapping() {
        for scale in [0.875, 1., 1.125, 1.25] {
            for density in [1., 1.25, 1.5, 2., 2.75] {
                for label in ["正常", "未设置", "跟随全局"] {
                    let text =
                        label.chars().count() as f32 * f32::from(TEXT_SETTINGS_BODY.size) * scale;
                    let width = trigger_width(text, scale, density);
                    let snapped = (width * scale * density).round() / density;
                    assert!(snapped - f32::from(picker::padding()) * scale >= text);
                }
            }
        }
    }

    #[test]
    fn missing_selection_differs_from_inheriting_an_explicit_none() {
        let items = [Choice::new(Some(1), "Custom"), Choice::new(None, "Global")];
        let width = METRIC_PICKER_MENU_WIDTH;
        assert!(menu_selection::<i32>(&[], Some(1), width).is_none());
        assert!(matches!(
            menu_selection(&items, None, width),
            Some((Some(1), menu::Presentation::Unselected))
        ));
        assert!(matches!(
            menu_selection(&items, Some(None), width),
            Some((None, menu::Presentation::Field(size))) if size == width
        ));
    }

    #[test]
    fn leading_icon_can_make_an_otherwise_inline_choice_wrap() {
        let panel = super::super::Panel::new(false);
        let width = BREAKPOINT_SETTINGS_CHOICE + panel.inset() * 2.;
        let room = panel.inner_width(width);
        let label = f32::from(picker::padding()) + f32::from(TEXT_SETTINGS_BODY.size);
        assert_eq!(inline_width(room, false, label), Some(label));

        let icon = Some(crate::design_system::IconName::Globe);
        let room = SettingRow::content_width(room, icon);
        assert_eq!(inline_width(room, false, label), None);
    }

    #[test]
    fn short_values_have_no_width_floor_and_long_values_wrap() {
        for (compact, room, limit) in [
            (
                true,
                BREAKPOINT_SETTINGS_CHOICE_COMPACT,
                BREAKPOINT_SETTINGS_CHOICE_COMPACT * 0.54,
            ),
            (
                false,
                BREAKPOINT_SETTINGS_CHOICE,
                logical::METRIC_SETTINGS_CHOICE_MIN,
            ),
        ] {
            assert_eq!(inline_width(room - 1., compact, 0.), None);
            let narrow = f32::from(picker::padding()) + f32::from(TEXT_SETTINGS_BODY.size) * 4.;
            assert_eq!(inline_width(room, compact, narrow), Some(narrow));
            assert_eq!(inline_width(room, compact, limit), Some(limit));
            assert_eq!(inline_width(room, compact, limit + 1.), None);
        }
    }
}
