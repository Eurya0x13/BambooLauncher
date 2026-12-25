use gpui_kit::component::{
    IndexPath, Sizable as _, Size, Theme,
    input::{Input, InputState, Textarea, TextareaState},
    select::{Select, SelectItem as SearchableListItem, SelectState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled, Window, div, px,
    transparent_black,
};

use super::motion::selection_amount;
use super::tokens::{
    BUTTON_DESKTOP_PADDING, BUTTON_LARGE, BUTTON_MEDIUM, ICON_INLINE, ICON_SMALL, RADIUS_CONTROL,
    RADIUS_NONE, SPACE_MICRO, SPACE_S1, SPACE_S3, SPACE_TIGHT, STROKE_FIELD, STROKE_FOCUS,
    TEXT_ACTION, TEXT_BODY, TEXT_H3, TEXT_LABEL, TEXT_MONO, TOOLBAR_FIELD_HEIGHT, ui_length,
};
use super::{Continuous, Curve};
use super::{IconName, StatusTone, control_glyph, palette, status};
use crate::i18n::LanguageChanged;
use std::{cell::Cell, f32::consts::TAU, time::Instant};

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
        choice_label(self.title()).into_any_element()
    }
}

/// The same label sits inside Kit selects and buttons in desktop choice popovers.
pub fn choice_label(label: SharedString) -> impl IntoElement {
    TEXT_BODY
        .apply(div().min_w_0().truncate().child(label))
        .font_weight(FontWeight::MEDIUM)
        .when(cfg!(target_os = "android"), |label| label.pl(SPACE_S1))
        .py(ui_length(SPACE_MICRO))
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
    let input = standard_input(id, accessible_label(label, error), state, cx);
    field(
        id,
        label,
        FieldFrame::new(id, Some(background), input, state, error.is_some(), cx),
        error,
        cx,
    )
}

/// Use when the row already explains the input. Keep the accessible name and
/// the standard field height without repeating the label above the control.
pub fn inline_text_field(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    background: Hsla,
    cx: &App,
) -> impl IntoElement {
    let input = standard_input(id, label.into(), state, cx).cleanable(true);
    FieldFrame::toolbar(id, background, input, state, cx)
}

pub fn search_field(
    id: &'static str,
    label: &'static str,
    visible_label: bool,
    state: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let colors = palette(cx);
    let background = if cfg!(target_os = "android") {
        colors.floating_surface()
    } else {
        colors.control_surface()
    };

    search_field_on(id, label, visible_label, state, background, cx)
}

pub fn search_field_on(
    id: &'static str,
    label: &'static str,
    visible_label: bool,
    state: &Entity<InputState>,
    background: Hsla,
    cx: &App,
) -> impl IntoElement {
    let input = search_input(id, label, state, cx);

    div()
        .flex()
        .flex_col()
        .gap(SPACE_S1)
        .children(visible_label.then(|| TEXT_LABEL.apply(div().child(label))))
        .child(FieldFrame::toolbar(id, background, input, state, cx))
}

impl super::PickerBar {
    pub fn search(
        id: &'static str,
        label: &'static str,
        state: &Entity<InputState>,
        cx: &App,
    ) -> impl IntoElement {
        let height = ui_length(Self::height());
        let input = search_input(id, label, state, cx).h(height).min_h(height);
        FieldFrame::new(
            id,
            Some(palette(cx).control_surface()),
            input,
            state,
            false,
            cx,
        )
    }
}

fn search_input(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    cx: &App,
) -> Input {
    standard_input(id, label.into(), state, cx)
        .when(cfg!(target_os = "android"), |input| input.px(SPACE_TIGHT))
        .prefix(
            div()
                .text_color(palette(cx).text_muted)
                .child(if cfg!(target_os = "android") {
                    control_glyph(IconName::Search, ICON_SMALL).with_size(ICON_SMALL)
                } else {
                    control_glyph(IconName::Search, ICON_INLINE)
                }),
        )
        .cleanable(true)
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
        FieldFrame::new(id, None, TEXT_MONO.apply(control), state, false, cx),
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
    let select = menu_control(id, label, state, placeholder, None, cx);
    field(
        id,
        label,
        FieldFrame::new(id, Some(background), select, state, false, cx).menu(),
        None,
        cx,
    )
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
        id,
        None,
        menu_control(id, label, state, placeholder, popup_width, cx),
        state,
        false,
        cx,
    )
    .menu()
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
            .px(Size::Medium.input_px()),
        cx,
    )
    .font_weight(FontWeight::MEDIUM)
}

fn edit_surface<T: Styled>(control: T, cx: &App) -> T {
    let colors = palette(cx);

    control
        .rounded(RADIUS_NONE)
        .bg(transparent_black())
        .text_color(colors.text)
        .border_0()
}

fn single_line<T: Styled>(control: T, cx: &App) -> T {
    // Kit sets a fixed input height. Match the adjacent buttons at every UI scale.
    let control = edit_surface(control, cx)
        .h(ui_length(BUTTON_MEDIUM))
        .min_h(ui_length(BUTTON_MEDIUM));
    if cfg!(target_os = "android") {
        TEXT_ACTION.apply(control.py(SPACE_S1))
    } else {
        TEXT_ACTION.apply(
            control
                .px(ui_length(BUTTON_DESKTOP_PADDING))
                .py(ui_length(SPACE_S1)),
        )
    }
}

fn accessible_label(label: &'static str, error: Option<&'static str>) -> SharedString {
    match error {
        Some(error) => format!("{label}。{error}").into(),
        None => label.into(),
    }
}

/// Illustrated forms use a roomier input and a soft halo in place of the focus ring.
pub struct SheetFields {
    pub compact: bool,
    pub background: Hsla,
}

impl SheetFields {
    pub fn inline_text(
        &self,
        id: &'static str,
        label: &'static str,
        state: &Entity<InputState>,
        invalid: bool,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let height = if cfg!(target_os = "android") {
            px(44.)
        } else {
            BUTTON_LARGE
        };
        let input = standard_input(id, label.into(), state, cx)
            .text_size(ui_length(TEXT_H3.size))
            .h(ui_length(height))
            .min_h(ui_length(height))
            .when(cfg!(target_os = "android"), |input| {
                input.px(ui_length(SPACE_S3))
            });

        FieldFrame::new(id, Some(self.background), input, state, invalid, cx).illustrated()
    }

    fn frame(
        &self,
        id: &'static str,
        control: impl IntoElement + Styled,
        state: &impl Focusable,
        error: bool,
        cx: &App,
    ) -> FieldFrame {
        let control = if cfg!(target_os = "android") {
            let height = px(if self.compact { 35. } else { 41. });
            control.h(height).min_h(height).px(SPACE_S3)
        } else {
            let height = ui_length(if self.compact {
                BUTTON_MEDIUM
            } else {
                BUTTON_LARGE
            });
            control.h(height).min_h(height)
        };

        FieldFrame::new(id, Some(self.background), control, state, error, cx).illustrated()
    }

    pub fn text(
        &self,
        id: &'static str,
        label: &'static str,
        state: &Entity<InputState>,
        error: Option<&'static str>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let input = standard_input(id, accessible_label(label, error), state, cx);
        field(
            id,
            label,
            self.frame(id, input, state, error.is_some(), cx),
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
        field(
            id,
            label,
            self.frame(id, select, state, false, cx).menu(),
            None,
            cx,
        )
    }
}

#[derive(IntoElement)]
struct FieldFrame {
    id: &'static str,
    background: Option<Hsla>,
    illustrated: bool,
    menu: bool,
    error: bool,
    content: AnyElement,
    focus: FocusHandle,
}

impl FieldFrame {
    fn new(
        id: &'static str,
        background: Option<Hsla>,
        content: impl IntoElement + Styled,
        state: &impl Focusable,
        error: bool,
        cx: &App,
    ) -> Self {
        Self {
            id,
            background,
            illustrated: false,
            menu: false,
            error,
            content: content.into_any_element(),
            focus: state.focus_handle(cx),
        }
    }

    fn toolbar(
        id: &'static str,
        background: Hsla,
        input: Input,
        state: &Entity<InputState>,
        cx: &App,
    ) -> Self {
        let height = ui_length(TOOLBAR_FIELD_HEIGHT);
        let input = input.h(height).min_h(height);

        Self::new(id, Some(background), input, state, false, cx)
    }

    fn illustrated(mut self) -> Self {
        self.illustrated = true;
        self
    }

    /// A select keeps its tint while focused, which includes the time its popup is open.
    fn menu(mut self) -> Self {
        self.menu = true;
        self
    }
}

impl RenderOnce for FieldFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let dark = colors.canvas.l < 0.5;
        let base_id = ElementId::Name(self.id.into());
        let hover_state =
            window.use_keyed_state((base_id.clone(), "field-hovered"), cx, |_, _| false);
        let hovered = *hover_state.read(cx);
        let hover_t = selection_amount(
            (base_id.clone(), "field-hover-t").into(),
            hovered,
            window,
            cx,
        );
        let focus_t = selection_amount(
            (base_id.clone(), "field-focus").into(),
            self.focus.is_focused(window),
            window,
            cx,
        );
        let shake_state = window.use_keyed_state((base_id.clone(), "field-shake"), cx, |_, _| {
            Cell::new((false, None::<Instant>))
        });
        let (was_error, mut started) = shake_state.read(cx).get();
        if self.error && !was_error && !cx.reduce_motion() {
            started = Some(Instant::now());
        } else if !self.error {
            started = None;
        }
        let mut shift = 0.;
        if let Some(at) = started {
            let t = at.elapsed().as_secs_f32() / 0.26;
            if t < 1. && !cx.reduce_motion() {
                window.request_animation_frame();
                shift = (t * 2.5 * TAU).sin() * (1. - t) * 4.;
            } else {
                started = None;
            }
        }
        shake_state.read(cx).set((self.error, started));

        let rest_fill = colors.field_surface(self.background);
        let tint = if self.menu {
            hover_t.max(focus_t)
        } else {
            hover_t * (1. - focus_t)
        };
        let mut fill = colors.state_layer(rest_fill, tint, 0.);
        if self.error {
            fill = fill.blend(colors.danger.opacity(if dark { 0.11 } else { 0.07 }));
        }

        let border = if self.error {
            colors.danger
        } else {
            transparent_black()
        };
        let surface = div()
            .absolute()
            .inset_0()
            .bg(fill)
            .border(STROKE_FIELD)
            .border_color(border)
            .g2_stroke(Curve::Control, STROKE_FIELD);

        // A pointer-opened menu already shows its active tint. Keep the ring for keyboard
        // navigation and assistive technology, just like the button-backed choice menus.
        let show_ring = !self.menu
            || self.illustrated
            || window.last_input_was_keyboard()
            || window.is_a11y_active();
        let focus_mark = (show_ring && focus_t > 0.01).then(|| {
            let inset = if self.error {
                STROKE_FIELD
            } else {
                Pixels::ZERO
            };

            div()
                .absolute()
                .inset(inset)
                .border(STROKE_FOCUS)
                .border_color(colors.focus_ring.opacity(focus_t))
                .g2_stroke(Curve::Uniform(RADIUS_CONTROL - inset), STROKE_FOCUS)
        });

        div()
            .id((base_id, "frame"))
            .relative()
            .left(px(shift))
            .min_w_0()
            .on_hover(move |&inside, _, cx| {
                hover_state.update(cx, |state, cx| {
                    if *state != inside {
                        *state = inside;
                        cx.notify();
                    }
                });
            })
            .child(surface)
            .child(self.content)
            .children(focus_mark)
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
