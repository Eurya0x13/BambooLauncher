#[macro_use]
extern crate bamboo_i18n;

use bamboo_design::design_system;

mod hold;
pub use hold::{dragged, on_hold};
pub mod menu;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, Length, ObjectFit, ParentElement as _, Pixels, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Window, div, img, point,
};

use crate::design_system::{
    Button, ButtonVariant, Choice, Continuous as _, Curve, IconName, InputEvent, InputState,
    SelectEvent, SelectFieldState, icon, localized_placeholder, new_select, palette, tag,
    tokens::*,
};

pub fn row() -> Div {
    div().flex().items_center().gap(SPACE_S3)
}

pub fn column() -> Div {
    div().flex().flex_col().min_w_0().gap(SPACE_S3)
}

/// A full-width choice that leads to another step in a dialog.
pub fn dialog_item(
    id: impl Into<gpui_kit::ElementId>,
    glyph: IconName,
    label: &'static str,
    detail: &'static str,
    cx: &App,
) -> Button {
    let content = row()
        .w_full()
        .py(SPACE_S2)
        .child(icon_tile(BUTTON_SMALL, cx).child(icon(glyph)))
        .child(
            column()
                .flex_1()
                .gap(SPACE_S1)
                .child(TEXT_H3.apply(div().child(label)))
                .child(TEXT_CAPTION.apply(muted(detail, cx))),
        )
        .child(icon(IconName::ChevronRight));

    Button::with_content(id, label, content)
        .tile()
        .full_width()
        .variant(ButtonVariant::Outline)
}

pub fn focus_text_on_desktop(
    input: &Entity<InputState>,
    container: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if cfg!(target_os = "android") {
        container.focus(window, cx);
    } else {
        input.focus_handle(cx).focus(window, cx);
    }
}

pub fn panel_on(surface: Hsla, cx: &App) -> Div {
    column()
        .bg(surface)
        .p(SPACE_S4)
        .border(STROKE_DIVIDER)
        .border_color(palette(cx).divider())
        .rounded(RADIUS_PANEL)
        .g2(Curve::Panel)
}

pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_color(palette(cx).text_muted).child(text.into())
}

pub fn empty(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    muted(text, cx)
        .id("empty-state")
        .role(Role::Status)
        .py(SPACE_S4)
}

pub fn picture(path: &'static str, size: Pixels) -> impl IntoElement {
    img(path)
        .size(size)
        .flex_shrink_0()
        .object_fit(ObjectFit::Contain)
}

pub fn mark(path: Option<&'static str>, fallback: IconName, size: Pixels, cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .size(size)
        .flex_shrink_0()
        .text_color(colors.text_muted)
        .flex()
        .items_center()
        .justify_center()
        .child(match path {
            Some(path) => img(path)
                .size(size)
                .rounded(size * 0.2)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => icon(fallback).into_any_element(),
        })
}

pub fn labels<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    parent_selected: bool,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .gap(SPACE_S1)
        .children(labels.into_iter().map(|label| {
            tag(label.to_owned(), None::<AnyElement>, parent_selected, cx).whitespace_nowrap()
        }))
}

pub fn field_row(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    field_row_element(label, value.into_any_element(), cx)
}

fn field_row_element(label: &'static str, value: AnyElement, cx: &App) -> Div {
    TEXT_DETAIL.apply(
        row()
            .justify_between()
            .flex_wrap()
            .py(SPACE_S1)
            .border_b(STROKE_DIVIDER)
            .border_color(palette(cx).divider())
            .child(muted(label, cx))
            .child(value),
    )
}

pub fn configuration_row(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    configuration_row_element(label, value.into_any_element(), cx)
}

fn configuration_row_element(label: &'static str, value: AnyElement, cx: &App) -> Div {
    TEXT_DETAIL.apply(
        row()
            .min_h(BUTTON_MEDIUM)
            .py(SPACE_S1)
            .border_b(STROKE_DIVIDER)
            .border_color(palette(cx).divider())
            .child(muted(label, cx).flex_shrink_0())
            .child(div().flex_1().min_w_0().text_right().child(value)),
    )
}

pub fn required_java_label(java: Option<u8>) -> String {
    java.map_or_else(|| tr!("待检测").into(), |version| format!("Java {version}"))
}

pub fn reset_scroll(scroll: &ScrollHandle) {
    scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
}

// These callbacks capture no state. Share the GPUI subscription across call sites.
pub fn input<V: 'static>(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<V>,
    on_change: fn(&mut V, &mut Context<V>),
) -> Entity<InputState> {
    let field = cx.new(|cx| {
        let placeholder = localized_placeholder(placeholder, window, cx);
        InputState::new(window, cx).placeholder(placeholder)
    });
    cx.subscribe(&field, move |view, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            on_change(view, cx);
            cx.notify();
        }
    })
    .detach();
    field
}

pub fn select<V: 'static, T: Clone + PartialEq + 'static>(
    choices: Vec<Choice<T>>,
    value: T,
    window: &mut Window,
    cx: &mut Context<V>,
    on_change: fn(&mut V, &T, &mut Context<V>),
) -> Entity<SelectFieldState<T>> {
    let field = new_select(choices, value, window, cx);
    cx.subscribe(&field, move |view, _, event, cx| {
        if let SelectEvent::Confirm(Some(value)) = event {
            on_change(view, value, cx);
            cx.notify();
        }
    })
    .detach();
    field
}

/// Route a page action to its owner without keeping the window alive.
pub struct Dispatch<A>(std::rc::Rc<dyn Fn(A, &mut Window, &mut App)>);

impl<A> Clone for Dispatch<A> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A: 'static> Dispatch<A> {
    pub fn new<V: 'static>(
        cx: &Context<V>,
        handle: fn(&mut V, A, &mut Window, &mut Context<V>),
    ) -> Self {
        let owner = cx.weak_entity();
        Self(std::rc::Rc::new(move |action, window, cx| {
            let _ = owner.update(cx, |view, cx| handle(view, action, window, cx));
        }))
    }

    pub fn change<T>(
        &self,
        action: impl Fn(&T) -> A + 'static,
    ) -> impl Fn(&T, &mut Window, &mut App) + 'static {
        let dispatch = self.0.clone();
        move |value, window, cx| dispatch(action(value), window, cx)
    }

    pub fn click(&self, action: A) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + use<A>
    where
        A: Clone,
    {
        let dispatch = self.0.clone();
        move |_, window, cx| dispatch(action.clone(), window, cx)
    }
}

/// A rounded backing for the glyph that leads a row.
pub fn icon_tile(size: impl Clone + Into<Length>, cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.surface_selected)
        .text_color(colors.accent)
        .g2(Curve::Control)
}

/// Names a group by purpose. Groups have no sequence numbers.
pub fn group_label(glyph: IconName, label: impl Into<SharedString>, cx: &App) -> Div {
    row()
        .gap(SPACE_S2)
        .child(
            div()
                .flex_shrink_0()
                .text_color(palette(cx).accent)
                .child(icon(glyph)),
        )
        .child(TEXT_H3.apply(div().child(label.into())))
}

pub fn group_heading(glyph: IconName, label: impl Into<SharedString>, cx: &App) -> Div {
    row()
        .min_h(ui_length(BUTTON_MEDIUM))
        .flex_wrap()
        .justify_between()
        .gap(SPACE_S2)
        .child(group_label(glyph, label, cx))
}

/// A group heading underlined for the rows below it.
pub fn detail_section(
    backdrop: bool,
    glyph: IconName,
    label: impl Into<SharedString>,
    cx: &App,
) -> Div {
    group_heading(glyph, label, cx)
        .min_h(ui_length(BUTTON_SMALL + SPACE_S2 + STROKE_DIVIDER))
        .pb(SPACE_S2)
        .border_b(STROKE_DIVIDER)
        .border_color(if backdrop {
            gpui_kit::transparent_black()
        } else {
            palette(cx).border
        })
}
