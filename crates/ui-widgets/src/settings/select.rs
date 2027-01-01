//! Select fields share selection entities and dispatch. Width depends on the surrounding row.
mod picker;

use super::SettingRow;
use crate::design_system::{
    ButtonState, Choice, SelectFieldState, content::text::SelectionFrame, tokens::*,
};
use crate::menu;
use crate::staging::{choose, line_width, units};
use gpui_kit::{
    AnyElement, App, Div, Entity, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, component::tooltip::Tooltip, div, prelude::FluentBuilder as _, px,
    relative,
};

const MAX_TRAILING_FRACTION: f32 = 0.54;

enum Placement {
    Trailing(Option<f32>),
    Row {
        room: f32,
        title: &'static str,
        hint: &'static str,
    },
    Full(Option<f32>),
}

#[derive(IntoElement)]
pub struct Select {
    id: &'static str,
    placement: Placement,
    value: SharedString,
    index: usize,
    style: picker::Style,
    menu: Box<dyn FnOnce(FieldWidth, picker::Frame, picker::Style, &App) -> Div>,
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
        control.placement = Placement::Full(None);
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

    /// Reserve space for the label when this row also contains another action.
    pub fn trailing_in(mut self, room: f32) -> Self {
        self.placement = Placement::Trailing(Some(room.max(0.)));
        self
    }

    /// Standalone fields can use the space that a settings row reserves for its title.
    pub fn full_width_in(mut self, room: f32) -> Self {
        self.placement = Placement::Full(Some(room.max(0.)));
        self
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
        if let Some(text) = fixed_value(items.as_ref(), state.read(cx).selected_value()) {
            let value = SettingRow::value(text.to_string(), cx)
                .min_w_0()
                .max_w(relative(MAX_TRAILING_FRACTION));
            return SettingRow::control(title, hint, value, cx).into_any_element();
        }

        Self::selection(id, title, state, items, cx)
            .in_row(width, title, hint)
            .into_any_element()
    }

    /// A standalone picker can share the measured title, hint and wrapping
    /// rules of an entity-backed row, including the full width on a second line.
    pub fn in_row(mut self, width: f32, title: &'static str, hint: &'static str) -> Self {
        self.placement = Placement::Row {
            room: width,
            title,
            hint,
        };
        self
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
            index: items
                .as_ref()
                .iter()
                .position(|choice| Some(&choice.value) == current.as_ref())
                .map_or(0, |i| i + 1),
            menu: Box::new(move |width, labels, mut style, cx| {
                let selection = menu_selection(items.as_ref(), current, width.trigger)
                    .filter(|_| !style.disabled);
                style.disabled = selection.is_none();
                let face = picker::face(id, title.clone(), labels, style, cx);
                let container = div().min_w_0();
                let Some(selection) = selection else {
                    return container.child(face(false, 1.).state(ButtonState::Disabled));
                };
                container.child(menu::attach_picker(
                    id,
                    face,
                    title,
                    items,
                    selection,
                    move |items, window| width.measure(items, window),
                    choose,
                ))
            }),
        }
    }
}

// A missing or obsolete choice still needs a way to select the remaining value.
fn fixed_value<T: Clone + PartialEq>(
    items: &[Choice<T>],
    current: Option<&T>,
) -> Option<SharedString> {
    match items {
        [only] if current == Some(&only.value) => Some(only.text()),
        _ => None,
    }
}

/// MochiListRow measures the trailing control before allocating the label column.
/// Keep the title intact and leave room for supporting text to wrap naturally.
fn fits_inline(room: f32, title: f32, picker: f32, compact: bool) -> bool {
    use logical::*;

    let limit = if compact {
        METRIC_SETTINGS_CHOICE_COMPACT_MAX
    } else {
        (room * 0.45).clamp(METRIC_SETTINGS_CHOICE_MIN, METRIC_SETTINGS_CHOICE_MAX)
    };
    let available = room - SPACE_S4;
    picker <= limit.min(available * MAX_TRAILING_FRACTION) && title + picker <= available
}

// Snap the whole trigger outwards. Rounding the label alone leaves a
// fractional chevron inset that can cost the last glyph after layout.
fn trigger_width(text: f32, scale: f32, density: f32) -> f32 {
    let width = text + f32::from(picker::padding()) * scale;
    (width * density).ceil() / density / scale
}

// The selected value can be a custom summary, wider than every option.
// Only measure menu labels while the popover is visible, including its exit.
struct FieldWidth {
    trigger: Pixels,
    limit: Pixels,
    value: SharedString,
}

impl FieldWidth {
    fn measure<T: Clone + PartialEq>(&self, items: &[Choice<T>], window: &Window) -> Pixels {
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        let size = TEXT_MENU_ITEM.size * scale;
        let measure = |label: &str| line_width(label, size, &style, window);
        let longest = items
            .iter()
            .map(|item| measure(&item.text()))
            .fold(measure(&self.value), f32::max);
        (px(longest.ceil()) + menu::choice_padding() * scale).min(self.limit)
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        let labels = SelectionFrame::sample(self.id, self.value.clone(), self.index, window, cx);
        let measure =
            |label: &str| line_width(label, TEXT_SETTINGS_BODY.size * scale, &style, window);
        let required = |width: f32| trigger_width(width, scale, window.scale_factor());
        let (room, available) = match self.placement {
            Placement::Row { room, .. } => (room, room),
            Placement::Trailing(Some(room)) => (room, room * MAX_TRAILING_FRACTION),
            Placement::Full(Some(room)) => (room, room),
            Placement::Trailing(None) | Placement::Full(None) => (f32::INFINITY, f32::INFINITY),
        };
        let visible = labels.width(|label| required(measure(label)).min(available));
        let width = units(visible);
        let trigger = width.to_pixels(window.rem_size());
        let limit = available.is_finite().then(|| {
            (units(available).to_pixels(window.rem_size()) - picker::padding() * scale)
                .max(Pixels::ZERO)
        });
        let frame = picker::Frame::new(labels, window.rem_size(), limit);
        let popup = FieldWidth {
            trigger,
            limit: px(room * scale),
            value: self.value.clone(),
        };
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
            Placement::Full(_) => return menu,
            Placement::Trailing(_) => {
                return menu
                    .w(width)
                    .max_w(relative(MAX_TRAILING_FRACTION))
                    .flex_shrink_0();
            }
            Placement::Row { title, hint, .. } => (title, hint),
        };
        let menu = menu.w(width).flex_shrink_0();
        let title_width = measure(title).ceil() / scale;
        if fits_inline(room, title_width, visible, compact_window(window)) {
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
    fn only_the_already_selected_single_option_is_read_only() {
        let options = [
            Choice::new(None::<u8>, "default"),
            Choice::new(Some(1), "GPU"),
        ];
        let single = &options[..1];
        assert_eq!(fixed_value(single, Some(&None)).as_deref(), Some("default"));
        assert_eq!(fixed_value(single, None), None);
        assert_eq!(fixed_value(single, Some(&Some(1))), None);
        assert_eq!(fixed_value(&options, Some(&None)), None);
        assert_eq!(fixed_value(&options[..0], None), None);
    }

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
    fn first_two_column_width_keeps_short_choices_beside_their_titles() {
        let panel = super::super::Panel::new(false);
        let width = (BREAKPOINT_SETTINGS_COLUMNS - logical::SPACE_S4) / 2.;
        let icon = Some(crate::design_system::IconName::Globe);
        let room = SettingRow::content_width(panel.inner_width(width), icon);
        let glyph = f32::from(TEXT_SETTINGS_BODY.size);
        let choice = trigger_width(8. * glyph, 1., 1.);
        assert!(fits_inline(room, 6. * glyph, choice, false));
        assert!(fits_inline(room, 6. * glyph, choice, true));
        assert!(!fits_inline(room, 11. * glyph, choice, false));
    }

    #[test]
    fn leading_icon_and_gap_are_charged_once_before_wrapping() {
        let title = 156.;
        let picker = 132.;
        let room = title + logical::SPACE_S4 + picker;
        let icon = Some(crate::design_system::IconName::Globe);
        for compact in [false, true] {
            assert!(fits_inline(room, title, picker, compact));
            assert!(!fits_inline(room - 1., title, picker, compact));
            let with_icon = SettingRow::content_width(room, icon);
            assert!(!fits_inline(with_icon, title, picker, compact));
            assert!(fits_inline(with_icon, title, 80., compact));
        }
    }

    #[test]
    fn short_titles_do_not_let_long_choices_crowd_the_description() {
        for compact in [false, true] {
            assert!(fits_inline(260., 32., 88., compact));
            assert!(!fits_inline(260., 32., 148., compact));
            assert!(!fits_inline(960., 32., 420., compact));
        }
    }
}
