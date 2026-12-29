//! The page keeps its input entity when a toolbar reflows.
use crate::design_system::{InputState, search_field};
use gpui_kit::{App, Div, Entity, ParentElement as _, Window, div};

pub struct ToolbarSearch<'a> {
    id: &'static str,
    label: &'static str,
    query: &'a Entity<InputState>,
}

impl<'a> ToolbarSearch<'a> {
    pub fn new(id: &'static str, label: &'static str, query: &'a Entity<InputState>) -> Self {
        Self { id, label, query }
    }

    /// Changing the hint must leave the current selection and IME composition intact.
    pub fn placeholder(self, text: &'static str, window: &mut Window, cx: &mut App) -> Self {
        if self.query.read(cx).presentation().placeholder().as_ref() != text {
            self.query
                .update(cx, |input, cx| input.set_placeholder(text, window, cx));
        }
        self
    }

    pub fn render(self, shortcut: bool) -> Div {
        div().child(search_field(self.id, self.label, self.query, shortcut))
    }
}
