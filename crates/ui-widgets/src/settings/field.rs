//! Form labels and picker controls share a single keyboard and selection path.
use super::Select;
use crate::column;
use crate::design_system::{SelectFieldState, tokens::*};
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
};

pub fn select_field<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    state: &Entity<SelectFieldState<T>>,
    cx: &App,
) -> impl IntoElement + use<T> {
    column()
        .id(id)
        .min_w_0()
        .gap(ui_length(SPACE_S1))
        .child(TEXT_LABEL.apply(div().child(label)))
        .child(Select::control(id, label, placeholder, state, cx))
}
