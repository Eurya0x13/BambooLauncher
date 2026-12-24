use gpui_kit::component::{
    IndexPath, Sizable as _, Size, Theme,
    input::{Input, InputState, Textarea, TextareaState},
    select::{Select, SelectItem as SearchableListItem, SelectState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, BoxShadow, Context, ElementId, Entity, FocusHandle,
    Focusable, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled, Window, div, point, px,
    transparent_black,
};

use super::motion::selection_amount;
use super::tokens::{
    BUTTON_LARGE, BUTTON_MEDIUM, ICON_SMALL, RADIUS_CONTROL, RADIUS_NONE, SPACE_S1, STROKE_DIVIDER,
    TEXT_BODY, TEXT_LABEL, TEXT_MONO, ui_length,
};
use super::{Continuous, Curve};
use super::{IconName, StatusTone, control_glyph, palette, status};
use crate::i18n::LanguageChanged;
use std::{cell::Cell, f32::consts::TAU, time::Instant};

const STROKE_FIELD_ACTIVE: Pixels = px(2.);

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
    let input = standard_input(id, accessible_label(label, error), state, cx);
    field(
        id,
        label,
        FieldFrame::new(
            id,
            FieldKind::Input,
            Some(background),
            input,
            state,
            error.is_some(),
            cx,
        ),
        error,
        cx,
    )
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
        .px(px(6.))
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
        .child(FieldFrame::new(
            id,
            FieldKind::Input,
            Some(background),
            input,
            state,
            false,
            cx,
        ))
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
        FieldFrame::new(
            id,
            FieldKind::Input,
            None,
            TEXT_MONO.apply(control),
            state,
            false,
            cx,
        ),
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
        FieldFrame::new(
            id,
            FieldKind::Select,
            Some(background),
            select,
            state,
            false,
            cx,
        ),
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
        FieldKind::Select,
        None,
        menu_control(id, label, state, placeholder, popup_width, cx),
        state,
        false,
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
        .border_0()
}

fn single_line<T: Styled>(control: T, cx: &App) -> T {
    TEXT_BODY.apply(
        // Kit gives inputs a desktop height. Apply the same scaled outer
        // height as adjacent buttons and selects.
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

/// Illustrated forms use a roomier input with the shared soft-fill frame.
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
        let input = standard_input(id, label.into(), state, cx)
            .text_size(ui_length(px(16.)))
            .h(ui_length(px(44.)))
            .min_h(ui_length(px(44.)))
            .px(ui_length(px(12.)));

        FieldFrame::new(
            id,
            FieldKind::Input,
            Some(self.background),
            input,
            state,
            invalid,
            cx,
        )
    }

    fn frame(
        &self,
        id: &'static str,
        kind: FieldKind,
        control: impl IntoElement + Styled,
        state: &impl Focusable,
        error: bool,
        cx: &App,
    ) -> FieldFrame {
        let height = px(if self.compact { 35. } else { 41. });
        let control = control.h(height).min_h(height).px(px(12.));

        FieldFrame::new(id, kind, Some(self.background), control, state, error, cx)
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
            self.frame(id, FieldKind::Input, input, state, error.is_some(), cx),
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
            self.frame(id, FieldKind::Select, select, state, false, cx),
            None,
            cx,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldKind {
    Input,
    Select,
}

#[derive(IntoElement)]
struct FieldFrame {
    id: &'static str,
    kind: FieldKind,
    background: Option<Hsla>,
    error: bool,
    content: AnyElement,
    focus: FocusHandle,
}

impl FieldFrame {
    fn new(
        id: &'static str,
        kind: FieldKind,
        background: Option<Hsla>,
        content: impl IntoElement + Styled,
        state: &impl Focusable,
        error: bool,
        cx: &App,
    ) -> Self {
        Self {
            id,
            kind,
            background,
            error,
            content: content.into_any_element(),
            focus: state.focus_handle(cx),
        }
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

        let rest_fill = match self.background {
            Some(bg) if bg.a < 1. => colors.surface_raised.opacity(bg.a),
            Some(bg) if bg == colors.surface => colors.surface_raised,
            Some(bg) => bg,
            None => colors.surface_raised,
        };
        let hover_fill = if dark {
            rest_fill.blend(colors.surface_pressed.opacity(0.55))
        } else {
            rest_fill.blend(colors.surface_hover.opacity(0.95))
        };
        let focus_fill = if dark {
            colors
                .surface
                .blend(colors.surface_raised.opacity(0.45))
                .opacity(rest_fill.a)
        } else {
            colors.surface.opacity(rest_fill.a)
        };
        let mut fill = rest_fill
            .blend(hover_fill.opacity(hover_t * (1. - focus_t)))
            .blend(focus_fill.opacity(focus_t));
        if self.error {
            fill = fill.blend(colors.danger.opacity(if dark { 0.11 } else { 0.07 }));
        }

        let active_stroke = if self.error {
            Some(colors.danger)
        } else if focus_t > 0.01 {
            Some(colors.accent.opacity(focus_t))
        } else {
            None
        };
        let select_edge =
            (self.kind == FieldKind::Select && !self.error && focus_t < 0.99).then(|| {
                colors
                    .border
                    .blend(colors.border_control.opacity(0.45 * hover_t))
                    .opacity(0.85 * (1. - focus_t))
            });
        let shadow_alpha = if dark || self.error {
            0.
        } else if self.kind == FieldKind::Select {
            0.16 + 0.14 * focus_t
        } else {
            0.28 * focus_t
        };

        let mut surface = div().absolute().inset_0().bg(fill);
        if shadow_alpha > 0.01 {
            surface = surface.shadow(vec![BoxShadow {
                color: colors.shadow.opacity(shadow_alpha),
                offset: point(px(0.), px(1.)),
                blur_radius: px(3.),
                spread_radius: px(0.),
                inset: false,
            }]);
        }

        let surface = surface.rounded(RADIUS_CONTROL).g2(Curve::Control);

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
            .when_some(select_edge, |frame, color| {
                let edge = div()
                    .absolute()
                    .inset_0()
                    .border(STROKE_DIVIDER)
                    .border_color(color);

                frame.child(edge.g2_stroke(Curve::Control, STROKE_DIVIDER))
            })
            .child(self.content)
            .when_some(active_stroke, |frame, color| {
                let border = div()
                    .absolute()
                    .inset_0()
                    .border(STROKE_FIELD_ACTIVE)
                    .border_color(color);

                frame.child(border.g2_stroke(Curve::Control, STROKE_FIELD_ACTIVE))
            })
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
