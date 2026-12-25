//! Settings reuse the same menu, keyboard navigation and arrow as library filters.
#[cfg(not(target_os = "android"))]
use crate::design_system::{Choice, SelectFieldState};
use crate::design_system::{palette, tokens::*};
#[cfg(not(target_os = "android"))]
use crate::desktop::staging::{field_face, filter_menu};
use crate::desktop::{home::shadow, staging::line_width};
#[cfg(not(target_os = "android"))]
use gpui_kit::Entity;
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, Window, div, px, relative,
};

#[cfg(not(target_os = "android"))]
pub(super) fn selection<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    field: &Entity<SelectFieldState<T>>,
    choices: impl AsRef<[Choice<T>]> + 'static,
    cx: &App,
) -> AnyElement {
    let Some(current) = field.read(cx).selected_value().cloned() else {
        return super::game::menu(id, label, field, cx);
    };
    let value = choices
        .as_ref()
        .iter()
        .find(|item| item.value == current)
        .map_or_else(|| tr!("请选择").into(), Choice::text);
    let face = field_face(id, value.clone(), false, false, cx);
    let menu = filter_menu(id, label, face, choices, current, field);
    frame(value, menu.w_full())
}

pub(super) fn frame(value: SharedString, menu: impl IntoElement) -> AnyElement {
    Field {
        value,
        menu: menu.into_any_element(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Field {
    value: SharedString,
    menu: AnyElement,
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let text = line_width(&self.value, TEXT_ACTION.size * scale, &style, window);
        let fixed = BUTTON_DESKTOP_PADDING * 2. + SPACE_S2 + ICON_SMALL;
        let width = (px((text / scale).ceil()) + fixed + SPACE_S1).clamp(px(196.), px(336.));
        // A white control needs slight elevation on the nearly white settings sheet.
        let shade = palette(cx).shadow.opacity(0.10);
        div()
            .w(ui_length(width))
            .max_w(relative(0.54))
            .min_w_0()
            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
            .rounded(RADIUS_CONTROL)
            .shadow(vec![shadow(shade, 1., 7., 0.)])
            .child(self.menu)
    }
}
