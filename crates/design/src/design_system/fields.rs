use gpui_kit::component::{
    IndexPath, Theme,
    input::{Input, InputState, Textarea, TextareaState},
    select::{SelectEvent, SelectItem as SearchableListItem},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled, Window, div, px,
    transparent_black,
};

use super::motion::selection_amount;
use super::tokens::{
    BUTTON_LARGE, BUTTON_MEDIUM, BUTTON_PADDING, RADIUS_NONE, SPACE_MICRO, SPACE_S1, SPACE_S3,
    STROKE_CONTROL, STROKE_FOCUS, TEXT_ACTION, TEXT_BODY, TEXT_LABEL, TEXT_MONO,
    TOOLBAR_FIELD_HEIGHT, ui_length,
};
use super::{Continuous, Curve};
use super::{StatusTone, palette, status};
use crate::i18n::LanguageChanged;
use std::{cell::Cell, f32::consts::TAU, rc::Rc, time::Instant};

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

/// Shared label for choice buttons and list items.
pub fn choice_label(label: SharedString) -> impl IntoElement {
    TEXT_BODY
        .label(div().min_w_0().truncate(), label)
        .font_weight(FontWeight::MEDIUM)
        .py(ui_length(SPACE_MICRO))
}

fn choice_index<T: PartialEq>(items: &[Choice<T>], selected: Option<&T>) -> Option<usize> {
    let value = selected?;
    items.iter().position(|item| &item.value == value)
}

/// Keep the complete option list available to every picker, even before a selection.
pub struct SelectFieldState<T> {
    choices: Rc<[Choice<T>]>,
    selected: Option<usize>,
    focus: FocusHandle,
}

impl<T: Clone + PartialEq + 'static> EventEmitter<SelectEvent<Vec<Choice<T>>>>
    for SelectFieldState<T>
{
}

impl<T: 'static> Focusable for SelectFieldState<T> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<T: PartialEq + 'static> SelectFieldState<T> {
    pub fn new(choices: Vec<Choice<T>>, selected: Option<usize>, cx: &mut Context<Self>) -> Self {
        Self {
            selected: selected.filter(|&i| i < choices.len()),
            choices: choices.into(),
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    pub fn choices(&self) -> Rc<[Choice<T>]> {
        self.choices.clone()
    }

    pub fn selected_value(&self) -> Option<&T> {
        self.selected.map(|i| &self.choices[i].value)
    }

    pub fn set_items(&mut self, items: Vec<Choice<T>>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = choice_index(&items, self.selected_value());
        self.choices = items.into();
        cx.notify();
    }

    pub fn set_selected_index(
        &mut self,
        index: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = index
            .map(|index| index.row)
            .filter(|&i| i < self.choices.len());
        if self.selected != next {
            self.selected = next;
            cx.notify();
        }
    }

    pub fn set_selected_value(&mut self, value: &T, window: &mut Window, cx: &mut Context<Self>) {
        let index = choice_index(&self.choices, Some(value));
        self.set_selected_index(index.map(IndexPath::new), window, cx);
    }
}

pub fn new_select<T: Clone + PartialEq + 'static>(
    choices: Vec<Choice<T>>,
    value: T,
    _: &mut Window,
    cx: &mut App,
) -> Entity<SelectFieldState<T>> {
    let selected = choice_index(&choices, Some(&value));
    cx.new(|cx| SelectFieldState::new(choices, selected, cx))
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

mod search;
pub use search::search_field;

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
    TEXT_ACTION.apply(
        control
            .px(ui_length(BUTTON_PADDING))
            .py(ui_length(SPACE_S1)),
    )
}

fn accessible_label(label: &'static str, error: Option<&'static str>) -> SharedString {
    match error {
        Some(error) => format!("{label}。{error}").into(),
        None => label.into(),
    }
}

/// Illustrated forms use a roomier input.
pub struct SheetFields {
    pub compact: bool,
    pub background: Hsla,
}

impl SheetFields {
    fn frame(
        &self,
        id: &'static str,
        control: impl IntoElement + Styled,
        state: &impl Focusable,
        error: bool,
        cx: &App,
    ) -> FieldFrame {
        let height = ui_length(if self.compact {
            BUTTON_MEDIUM
        } else {
            BUTTON_LARGE
        });
        let control = control.h(height).min_h(height).px(ui_length(SPACE_S3));

        FieldFrame::new(id, Some(self.background), control, state, error, cx)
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
}

#[derive(IntoElement)]
struct FieldFrame {
    id: &'static str,
    background: Option<Hsla>,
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
}

// Mochi TextFieldParts.kt: initial composition and redraws are silent.
// Reject still fires for a new validation failure with reduced motion.
#[derive(Clone, Copy, Default)]
struct Validation {
    previous: Option<bool>,
    started: Option<Instant>,
}

impl Validation {
    fn update(&mut self, error: bool, reduced: bool, now: Instant) -> bool {
        let reject = self.previous.replace(error) == Some(false) && error;
        if !error || reduced {
            self.started = None;
        } else if reject {
            self.started = Some(now);
        }
        reject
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
            Cell::new(Validation::default())
        });
        let mut validation = shake_state.read(cx).get();
        let now = Instant::now();
        if validation.update(self.error, cx.reduce_motion(), now) && window.is_window_active() {
            #[cfg(target_os = "android")]
            crate::android::launcher_feedback(cx, crate::android::Haptic::Reject);
        }
        let mut shift = 0.;
        if let Some(at) = validation.started {
            let t = now.saturating_duration_since(at).as_secs_f32() / 0.26;
            if t < 1. {
                window.request_animation_frame();
                shift = (t * 2.5 * TAU).sin() * (1. - t) * 4.;
            } else {
                validation.started = None;
            }
        }
        shake_state.read(cx).set(validation);

        let rest_fill = colors.field_surface(self.background);
        let tint = hover_t * (1. - focus_t);
        let mut fill = colors.state_layer(rest_fill, tint, 0.);
        if self.error {
            fill = fill.blend(colors.danger.opacity(if dark { 0.11 } else { 0.07 }));
        }

        let border = if self.error {
            colors.danger
        } else {
            gpui_kit::transparent_black()
        };
        let stroke = STROKE_CONTROL;
        let surface = div()
            .absolute()
            .inset_0()
            .bg(fill)
            .border(stroke)
            .border_color(border)
            .g2_stroke(Curve::Control, stroke);

        let focus_mark = (focus_t > 0.01).then(|| {
            let inset = if self.error { stroke } else { Pixels::ZERO };

            div()
                .absolute()
                .inset(inset)
                .border(STROKE_FOCUS)
                .border_color(colors.focus_ring.opacity(focus_t))
                .g2_stroke(Curve::control_inset(inset), STROKE_FOCUS)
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
        .child(TEXT_LABEL.label(div(), label))
        .child(control)
        .when_some(error, |field, error| {
            field.child(
                status(error, StatusTone::Danger, cx)
                    .id("field-error")
                    .role(Role::Status),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_rejects_only_new_failures_even_with_reduced_motion() {
        let now = Instant::now();
        let mut state = Validation::default();
        assert!(!state.update(true, false, now));
        assert!(state.started.is_none());
        assert!(!state.update(false, false, now));
        assert!(state.update(true, false, now));
        assert_eq!(state.started, Some(now));
        assert!(!state.update(true, true, now));
        assert!(state.started.is_none());
        assert!(!state.update(false, true, now));
        assert!(state.update(true, true, now));
        assert!(!state.update(true, false, now));
        assert!(state.started.is_none());
    }

    #[test]
    fn replacing_choices_tracks_values_and_keeps_unselected_distinct_from_none() {
        let mut choices = [
            Choice::new(None, "Follow default"),
            Choice::new(Some(21), "Java 21"),
        ];
        assert_eq!(choice_index(&choices, None), None);
        assert_eq!(choice_index(&choices, Some(&None)), Some(0));

        choices.reverse();
        assert_eq!(choice_index(&choices, Some(&None)), Some(1));
        assert_eq!(choice_index(&choices, Some(&Some(21))), Some(0));
        assert_eq!(choice_index(&choices, Some(&Some(25))), None);
        assert_eq!(choice_index(&[], Some(&Some(21))), None);
    }
}
