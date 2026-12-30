// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiSuggestionField.kt adapted to GPUI. The editor keeps focus during list navigation.
use crate::{
    column,
    design_system::{
        Continuous as _, Curve, InputEvent, InputState, content::text::blur_text_in_place,
        list_scrollbar, palette, text_field, tokens::*,
    },
    row,
};
use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable as _, InputPreference, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, uniform_list,
};
use std::rc::Rc;

#[derive(Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub name: SharedString,
    pub value: SharedString,
}

impl Suggestion {
    pub fn new(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }

    fn matches(&self, query: &str) -> bool {
        self.name.to_lowercase().contains(query) || self.value.to_lowercase().contains(query)
    }
}

#[derive(IntoElement)]
pub struct SuggestionField {
    id: &'static str,
    label: &'static str,
    input: Entity<InputState>,
    items: Rc<[Suggestion]>,
    return_focus: FocusHandle,
    parent: Option<ScrollHandle>,
    enabled: bool,
}

impl SuggestionField {
    pub fn new(
        id: &'static str,
        label: &'static str,
        input: &Entity<InputState>,
        items: Rc<[Suggestion]>,
        return_focus: &FocusHandle,
    ) -> Self {
        Self {
            id,
            label,
            input: input.clone(),
            items,
            return_focus: return_focus.clone(),
            parent: None,
            enabled: true,
        }
    }

    pub fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.parent = Some(scroll.clone());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Highlight(Option<usize>),
    Choose(usize),
    Close,
}

fn command(key: &str, current: Option<usize>, count: usize, composing: bool) -> Option<Action> {
    if composing || count == 0 {
        return None;
    }
    match key {
        "down" => Some(Action::Highlight(Some(
            current.map_or(0, |i| (i + 1).min(count - 1)),
        ))),
        "up" => Some(Action::Highlight(current?.checked_sub(1))),
        "enter" | "numpadenter" | "numpad_enter" => {
            current.filter(|&i| i < count).map(Action::Choose)
        }
        "escape" => Some(Action::Close),
        _ => None,
    }
}

struct Session {
    input: Entity<InputState>,
    return_focus: FocusHandle,
    source: Rc<[Suggestion]>,
    query: Option<SharedString>,
    options: Rc<[Suggestion]>,
    highlight: Option<usize>,
    scroll: UniformListScrollHandle,
    reveal: bool,
    viewport: Option<(Pixels, Pixels)>,
    _keys: Subscription,
    _events: Subscription,
}

impl Session {
    fn new(field: &SuggestionField, window: &Window, cx: &mut Context<Self>) -> Self {
        let input = field.input.clone();
        let focus = input.focus_handle(cx);
        let weak = cx.weak_entity();
        // Dialog and editor bindings run before capture_key_down. Intercept only
        // while this editor is focused, and let IME/modified keys through untouched.
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if !focus.is_focused(window)
                || event.keystroke.modifiers.modified()
                || event.input_preference == InputPreference::CharacterInput
            {
                return;
            }
            let key = event.keystroke.key.as_str();
            let _ = weak.update(cx, |state, cx| {
                let input = state.input.read(cx);
                let Some(action) = command(
                    key,
                    state.highlight,
                    state.options.len(),
                    input.is_composing(),
                ) else {
                    return;
                };
                if !input.is_editable() || state.query.as_ref() != Some(&input.value()) {
                    return;
                }
                match action {
                    Action::Highlight(index) => {
                        state.highlight = index;
                        state
                            .scroll
                            .scroll_to_item(index.unwrap_or(0), ScrollStrategy::Nearest);
                        state.reveal = true;
                        cx.notify();
                    }
                    Action::Choose(i) => state.choose(i, window, cx),
                    Action::Close => state.return_focus.focus(window, cx),
                }
                window.prevent_default();
                cx.stop_propagation();
            });
        });
        let events = cx.subscribe_in(
            &input,
            window,
            |state, input, event: &InputEvent, window, cx| {
                // An unhighlighted Enter finishes manual entry. Only a confirmed
                // edit can reach this callback, never a raw IME keypress.
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false
                    }
                ) && state.query.as_ref() == Some(&input.read(cx).value())
                    && input.focus_handle(cx).is_focused(window)
                    && !input.read(cx).is_composing()
                {
                    state.return_focus.focus(window, cx);
                }
                cx.notify();
            },
        );
        Self {
            input,
            return_focus: field.return_focus.clone(),
            source: Rc::default(),
            query: None,
            options: Rc::default(),
            highlight: None,
            scroll: UniformListScrollHandle::new(),
            reveal: false,
            viewport: None,
            _keys: keys,
            _events: events,
        }
    }

    fn sync(&mut self, source: Rc<[Suggestion]>, query: Option<SharedString>) {
        if self.query == query && (Rc::ptr_eq(&self.source, &source) || self.source == source) {
            return;
        }
        self.source = source;
        self.query = query;
        self.highlight = None;
        self.options = match &self.query {
            None => Rc::default(),
            Some(q) if q.trim().is_empty() => self.source.clone(),
            Some(q) => {
                let q = q.trim().to_lowercase();
                self.source
                    .iter()
                    .filter(|item| item.matches(&q))
                    .cloned()
                    .collect()
            }
        };
        self.reveal = !self.options.is_empty();
        if self.reveal {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn choose(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        if !input.is_editable()
            || !self.input.focus_handle(cx).is_focused(window)
            || input.is_composing()
            || self.query.as_ref() != Some(&input.value())
        {
            return;
        }
        let Some(item) = self.options.get(i) else {
            return;
        };
        self.input.update(cx, |input, cx| {
            input.replace_all(item.value.clone(), window, cx)
        });
        self.return_focus.focus(window, cx);
        cx.notify();
    }
}

impl RenderOnce for SuggestionField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ("suggestions", self.input.entity_id());
        let state = window.use_keyed_state(id, cx, |window, cx| Session::new(&self, window, cx));
        let input = self.input.read(cx);
        let query = (self.enabled
            && input.is_editable()
            && !input.is_composing()
            && self.input.focus_handle(cx).is_focused(window))
        .then(|| input.value());
        let (options, highlighted, scroll, reveal) = state.update(cx, |state, _| {
            state.sync(self.items, query);
            // Refitting a short dialog can push the active result behind the footer.
            // Re-anchor only on a size change so manual scrolling remains possible.
            if let Some(parent) = &self.parent {
                let viewport = (window.viewport_size().height, parent.bounds().size.height);
                if state.viewport.replace(viewport) != Some(viewport) {
                    state.reveal = true;
                    if let Some(i) = state.highlight {
                        state.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                    }
                }
            }
            (
                state.options.clone(),
                state.highlight,
                state.scroll.clone(),
                std::mem::take(&mut state.reveal),
            )
        });
        let body = column()
            .w_full()
            .flex_none()
            .gap(ui_length(SPACE_S2))
            .child(text_field(self.id, self.label, &self.input, None, cx));
        if options.is_empty() {
            return body.id(id);
        }

        let height = ui_length(METRIC_SETTINGS_ROW).to_pixels(window.rem_size());
        let mut room = height * options.len().min(4) as f32;
        if let Some(parent) = &self.parent {
            let editor = TEXT_LABEL.line_height + SPACE_S1 + BUTTON_MEDIUM + SPACE_S2;
            let limit =
                parent.bounds().size.height - ui_length(editor).to_pixels(window.rem_size());
            room = room.min(height * (limit / height).floor().max(1.));
        }
        let list = uniform_list("choices", options.len(), move |range, _, cx| {
            let colors = palette(cx);
            range
                .map(|i| {
                    let item = &options[i];
                    let selected = highlighted == Some(i);
                    let state = state.clone();
                    let items = options.clone();
                    row()
                        .id(("choice", i))
                        .role(Role::ListBoxOption)
                        .aria_label(format!("{} {}", item.name, item.value))
                        .aria_selected(selected)
                        .aria_position_in_set(i + 1)
                        .aria_size_of_set(items.len())
                        .when(selected, |row| {
                            row.aria_active_descendant().bg(colors.surface_selected)
                        })
                        .hover(|row| row.bg(colors.surface_hover))
                        .cursor_pointer()
                        .w_full()
                        .h(height)
                        .px(ui_length(SPACE_S4))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, window, cx| {
                            state.update(cx, |state, cx| {
                                if Rc::ptr_eq(&state.options, &items) {
                                    state.choose(i, window, cx);
                                }
                            });
                        })
                        .child(
                            column()
                                .gap_0()
                                .min_w_0()
                                .flex_1()
                                .when(!item.name.is_empty(), |labels| {
                                    labels.child(
                                        TEXT_BODY.apply(
                                            div().overflow_hidden().child(blur_text_in_place(
                                                "name",
                                                item.name.clone(),
                                            )),
                                        ),
                                    )
                                })
                                .child(
                                    TEXT_LABEL.apply(
                                        div()
                                            .overflow_hidden()
                                            .text_color(colors.text_muted)
                                            .child(blur_text_in_place("value", item.value.clone())),
                                    ),
                                ),
                        )
                        .children(selected.then(|| crate::design_system::choice_mark(true, cx)))
                })
                .collect()
        })
        .size_full();
        // G2 appends a painted child. Install the surface before both the list
        // and its scrollbar so the opaque fill cannot cover either one.
        let panel = div()
            .id("candidate-list")
            .relative()
            .role(Role::ListBox)
            .aria_label(self.label)
            .h(room)
            .w_full()
            .flex_none()
            .bg(palette(cx).paper())
            .g2(Curve::Group)
            .overflow_hidden()
            .child(list_scrollbar(list, &scroll).size_full());
        body.child(panel)
            .when_some(self.parent.filter(|_| reveal), |body, parent| {
                body.on_children_prepainted(move |children, window, _| {
                    let Some(last) = children.last() else { return };
                    let remaining = last.bottom() - parent.bounds().bottom();
                    if remaining > Pixels::ZERO {
                        let mut offset = parent.offset();
                        offset.y -= remaining;
                        parent.set_offset(offset);
                        window.request_animation_frame();
                    }
                })
            })
            .id(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_requires_an_explicit_choice_and_yields_to_composition() {
        assert_eq!(command("enter", None, 2, false), None);
        assert_eq!(
            command("down", None, 2, false),
            Some(Action::Highlight(Some(0)))
        );
        assert_eq!(
            command("down", Some(1), 2, false),
            Some(Action::Highlight(Some(1)))
        );
        assert_eq!(
            command("up", Some(0), 2, false),
            Some(Action::Highlight(None))
        );
        assert_eq!(command("enter", Some(1), 2, false), Some(Action::Choose(1)));
        assert_eq!(command("escape", Some(1), 2, false), Some(Action::Close));
        for key in ["enter", "escape", "up", "down"] {
            assert_eq!(command(key, Some(0), 1, true), None);
            assert_eq!(command(key, None, 0, false), None);
        }
    }

    #[test]
    fn both_server_names_and_addresses_match() {
        let item = Suggestion::new("竹林 Creative", "PLAY.example.org:25566");
        assert!(item.matches("竹林"));
        assert!(item.matches("creative"));
        assert!(item.matches("play.example"));
        assert!(!item.matches("other"));
    }
}
