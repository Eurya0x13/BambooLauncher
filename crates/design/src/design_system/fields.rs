use gpui_kit::component::{
    IndexPath, Sizable as _, Size, Theme,
    input::{Input, InputState, Textarea, TextareaState},
    select::{Select, SelectItem as SearchableListItem, SelectState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, px, transparent_black,
};

use super::tokens::{
    BUTTON_LARGE, BUTTON_MEDIUM, ICON_SMALL, RADIUS_NONE, SPACE_S1, STROKE_FIELD, TEXT_BODY,
    TEXT_LABEL, TEXT_MONO, ui_length,
};
use super::tokens::{STROKE_FOCUS, STROKE_FOCUS_OFFSET};
use super::{Continuous, Curve};
use super::{IconName, StatusTone, control_glyph, palette, status};
use crate::i18n::LanguageChanged;

pub fn localized_placeholder(
    message: &'static str,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> &'static str {
    cx.observe_global_in::<LanguageChanged>(window, move |state, window, cx| {
        state.set_placeholder(tr!(message), window, cx);
    })
    .detach();
    tr!(message)
}

#[derive(Clone, PartialEq)]
pub struct Choice<T> {
    pub value: T,
    label: SharedString,
    localize: bool,
}

impl<T> Choice<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            localize: false,
        }
    }

    pub fn localized(value: T, message: &'static str) -> Self {
        Self {
            value,
            label: message.into(),
            localize: true,
        }
    }
}

impl<T: Clone + PartialEq> Choice<T> {
    pub fn text(&self) -> SharedString {
        self.title()
    }
}

impl<T: Clone + PartialEq> SearchableListItem for Choice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        if self.localize
            && let Some(label) = crate::i18n::translation(&self.label)
        {
            return label.into();
        }

        self.label.clone()
    }

    fn value(&self) -> &T {
        &self.value
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        TEXT_BODY.apply(div().child(self.title()))
    }
}

pub type SelectFieldState<T> = SelectState<Vec<Choice<T>>>;

pub fn new_select<T: Clone + PartialEq + 'static>(
    choices: Vec<Choice<T>>,
    value: T,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectFieldState<T>> {
    let index = choices.iter().position(|item| item.value == value);

    cx.new(|cx| {
        SelectFieldState::new(choices, index.map(|row| IndexPath::new(row)), window, cx)
            .searchable(false)
    })
}

pub fn text_field(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    error: Option<&'static str>,
    cx: &App,
) -> impl IntoElement {
    text_field_on(id, label, state, error, palette(cx).surface, cx)
}

pub fn text_field_on(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    error: Option<&'static str>,
    background: Hsla,
    cx: &App,
) -> impl IntoElement {
    let colors = palette(cx);
    let input = standard_input(id, accessible_label(label, error), state, cx)
        .bg(background)
        .when(error.is_some(), |input| input.border_color(colors.danger));
    field(id, label, FieldFrame::new(input, state, cx), error, cx)
}

pub fn search_field(
    id: &'static str,
    label: &'static str,
    visible_label: bool,
    state: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    search_field_on(id, label, visible_label, state, palette(cx).surface, cx)
}

pub fn search_field_on(
    id: &'static str,
    label: &'static str,
    visible_label: bool,
    state: &Entity<InputState>,
    background: Hsla,
    cx: &App,
) -> impl IntoElement {
    let input = standard_input(id, label.into(), state, cx)
        .bg(background)
        .prefix(
            div()
                .text_color(palette(cx).text_muted)
                .child(control_glyph(IconName::Search, ICON_SMALL).with_size(ICON_SMALL)),
        )
        .cleanable(true);

    div()
        .flex()
        .flex_col()
        .gap(SPACE_S1)
        .children(visible_label.then(|| TEXT_LABEL.apply(div().child(label))))
        .child(FieldFrame::new(input, state, cx))
}

fn standard_input(
    id: &'static str,
    label: SharedString,
    state: &Entity<InputState>,
    cx: &App,
) -> Input {
    single_line(
        Input::new(state)
            .id(id)
            .accessibility_id(id)
            .aria_label(label)
            .appearance(false),
        cx,
    )
}

pub fn technical_field(
    id: &'static str,
    label: &'static str,
    state: &Entity<TextareaState>,
    cx: &App,
) -> impl IntoElement {
    let control = edit_surface(
        Textarea::new(state)
            .accessibility_id(id)
            .aria_label(label)
            .appearance(false)
            .min_h(ui_length(BUTTON_LARGE))
            .font_family(Theme::global(cx).mono_font_family.clone()),
        cx,
    );

    field(
        id,
        label,
        FieldFrame::new(TEXT_MONO.apply(control), state, cx),
        None,
        cx,
    )
}

pub fn select_field<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    state: &Entity<SelectFieldState<T>>,
    cx: &App,
) -> impl IntoElement {
    select_field_on(id, label, placeholder, state, palette(cx).surface, cx)
}

pub fn select_field_on<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    state: &Entity<SelectFieldState<T>>,
    background: Hsla,
    cx: &App,
) -> impl IntoElement {
    let select = menu_control(id, label, state, placeholder, None, cx).bg(background);
    field(id, label, FieldFrame::new(select, state, cx), None, cx)
}

pub fn menu_field<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    state: &Entity<SelectFieldState<T>>,
    placeholder: &'static str,
    popup_width: Option<Pixels>,
    cx: &App,
) -> impl IntoElement {
    FieldFrame::new(
        menu_control(id, label, state, placeholder, popup_width, cx),
        state,
        cx,
    )
}

fn menu_control<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    state: &Entity<SelectFieldState<T>>,
    placeholder: &'static str,
    popup_width: Option<Pixels>,
    cx: &App,
) -> Select<Vec<Choice<T>>> {
    single_line(
        Select::new(state)
            .id(id)
            .accessibility_label(label)
            .placeholder(placeholder)
            .appearance(false)
            .when_some(popup_width, |select, width| select.menu_width(width))
            .with_size(Size::Large)
            // GPUI Kit shares the size between the field and its menu rows.
            .px(Size::Medium.input_px()),
        cx,
    )
}

fn edit_surface<T: Styled>(control: T, cx: &App) -> T {
    let colors = palette(cx);

    control
        .rounded(RADIUS_NONE)
        .bg(transparent_black())
        .text_color(colors.text)
        .border(STROKE_FIELD)
        .border_color(colors.border_control)
}

fn single_line<T: Styled>(control: T, cx: &App) -> T {
    TEXT_BODY.apply(
        // Kit gives inputs a desktop height. Apply the same scaled outer
        // height as adjacent buttons and selects, including the field stroke.
        edit_surface(control, cx)
            .h(ui_length(BUTTON_MEDIUM))
            .min_h(ui_length(BUTTON_MEDIUM))
            .py(SPACE_S1),
    )
}

fn accessible_label(label: &'static str, error: Option<&'static str>) -> SharedString {
    match error {
        Some(error) => format!("{label}。{error}").into(),
        None => label.into(),
    }
}

/// Illustrated forms use a roomier input and a flush focus halo.
pub struct SheetFields {
    pub compact: bool,
    pub background: Hsla,
}

impl SheetFields {
    fn frame(
        &self,
        control: impl IntoElement + Styled,
        state: &impl Focusable,
        error: bool,
        cx: &App,
    ) -> FieldFrame {
        let height = px(if self.compact { 35. } else { 41. });
        let control = control
            .h(height)
            .min_h(height)
            .px(px(12.))
            .bg(self.background);
        let mut frame = FieldFrame::new(control, state, cx);
        let colors = palette(cx);
        frame.halo = Some(if error { colors.danger } else { colors.accent });
        frame
    }

    pub fn text(
        &self,
        id: &'static str,
        label: &'static str,
        state: &Entity<InputState>,
        error: Option<&'static str>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let input = standard_input(id, accessible_label(label, error), state, cx)
            .when(error.is_some(), |input| {
                input.border_color(palette(cx).danger)
            });
        field(
            id,
            label,
            self.frame(input, state, error.is_some(), cx),
            error,
            cx,
        )
    }

    pub fn select<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        label: &'static str,
        placeholder: &'static str,
        state: &Entity<SelectFieldState<T>>,
        cx: &App,
    ) -> impl IntoElement + use<T> {
        let select = menu_control(id, label, state, placeholder, None, cx);
        field(id, label, self.frame(select, state, false, cx), None, cx)
    }
}

#[derive(IntoElement)]
struct FieldFrame {
    halo: Option<Hsla>,
    content: AnyElement,
    focus: FocusHandle,
}

impl FieldFrame {
    fn new(mut content: impl IntoElement + Styled, state: &impl Focusable, cx: &App) -> Self {
        let mut surface = div().absolute().inset_0().border(STROKE_FIELD);
        surface.style().background = content.style().background.take();
        surface.style().border_color = content.style().border_color.take();
        let content = div()
            .relative()
            .min_w_0()
            .child(surface.g2_stroke(Curve::Control, STROKE_FIELD))
            .child(content);

        Self {
            halo: None,
            content: content.into_any_element(),
            focus: state.focus_handle(cx),
        }
    }
}

impl RenderOnce for FieldFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        div().relative().min_w_0().child(self.content).when(
            self.focus.is_focused(window),
            |frame| {
                if let Some(color) = self.halo {
                    return frame
                        .child(
                            div()
                                .absolute()
                                .inset(-px(3.))
                                .border(px(3.))
                                .border_color(color.opacity(0.10))
                                .g2_stroke(Curve::Focus, px(3.)),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .border_1()
                                .border_color(color)
                                .g2(Curve::Control),
                        );
                }

                frame.child(
                    div()
                        .absolute()
                        .inset(-(STROKE_FOCUS + STROKE_FOCUS_OFFSET))
                        .border(STROKE_FOCUS)
                        .border_color(palette(cx).focus_ring)
                        .g2_stroke(Curve::Focus, STROKE_FOCUS),
                )
            },
        )
    }
}

fn field(
    id: &'static str,
    label: &'static str,
    control: impl IntoElement,
    error: Option<&'static str>,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .min_w_0()
        .flex()
        .flex_col()
        .gap(SPACE_S1)
        .child(TEXT_LABEL.apply(div().child(label)))
        .child(control)
        .when_some(error, |field, error| {
            field.child(
                status(error, StatusTone::Danger, cx)
                    .id("field-error")
                    .role(Role::Status),
            )
        })
}
