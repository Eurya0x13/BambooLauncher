#[macro_use]
extern crate bamboo_i18n;

pub mod export;
pub mod organize;
pub mod rows;
pub mod storage;

use bamboo_design::design_system::{Choice, InputState, SelectFieldState};
use bamboo_ui_model::{
    catalog::Loader,
    model::{Instance, ItemId},
};
use bamboo_ui_widgets::reset_scroll;
use gpui_kit::{App, Entity, FocusHandle, Focusable as _, ScrollHandle, Window};
use std::collections::{HashMap, HashSet};

pub struct InstanceList {
    pub organizer: organize::Organizer,
    pub query: Entity<InputState>,
    pub version: Entity<SelectFieldState<Option<String>>>,
    pub loader: Entity<SelectFieldState<Option<Loader>>>,
    pub grid_scroll: ScrollHandle,
    pub rows: rows::Rows,
    pub create_focus: FocusHandle,
    pub export_focus: FocusHandle,
    pub row_focus: HashMap<ItemId, FocusHandle>,
    pub filters_expanded: bool,
    pub multi_select: bool,
    pub selected: HashSet<ItemId>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub deduplicating: bool,
}

impl InstanceList {
    pub fn reset_scroll(&self) {
        reset_scroll(&self.grid_scroll);
        self.rows.reset_scroll();
    }

    pub fn filter<'a>(&'a self, cx: &'a App) -> impl Fn(&Instance) -> bool + 'a {
        let query = self.query.read(cx).value().trim().to_lowercase();
        let game = self
            .version
            .read(cx)
            .selected_value()
            .and_then(Option::as_deref);
        let loader = self.loader.read(cx).selected_value().copied().flatten();
        let group = self.organizer.filter.read(cx).selected_value();

        move |instance| {
            game.is_none_or(|game| game == instance.version)
                && loader.is_none_or(|loader| loader == instance.loader)
                && self.organizer.matches(instance.id, group)
                && (query.is_empty() || instance.name.to_lowercase().contains(&query))
        }
    }

    pub fn refresh(&mut self, instances: &[Instance], window: &mut Window, cx: &mut App) {
        self.organizer.refresh(instances, window, cx);
        self.row_focus
            .retain(|id, _| instances.iter().any(|item| item.id == *id));
        self.selected.retain(|id| self.row_focus.contains_key(id));

        for item in instances {
            self.row_focus
                .entry(item.id)
                .or_insert_with(|| cx.focus_handle());
        }

        self.version.update(cx, |state, cx| {
            state.set_items(version_choices(instances), window, cx)
        });

        if self.version.read(cx).selected_value().is_none() {
            self.version
                .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        }
    }

    pub fn filters_active(&self, cx: &App) -> bool {
        self.organizer
            .filter
            .read(cx)
            .selected_value()
            .is_some_and(|v| v != &organize::Filter::All)
            || !self.query.read(cx).value().trim().is_empty()
            || self
                .version
                .read(cx)
                .selected_value()
                .is_some_and(Option::is_some)
            || self
                .loader
                .read(cx)
                .selected_value()
                .is_some_and(Option::is_some)
    }

    pub fn clear(&self, window: &mut Window, cx: &mut App) {
        self.organizer.filter.update(cx, |state, cx| {
            state.set_selected_value(&organize::Filter::All, window, cx)
        });
        self.query
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.version
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.loader
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.reset_scroll();

        if !cfg!(target_os = "android") {
            self.query.focus_handle(cx).focus(window, cx);
        }
    }
}

pub fn version_choices(instances: &[Instance]) -> Vec<Choice<Option<String>>> {
    let mut versions: Vec<_> = instances.iter().map(|item| item.version.as_str()).collect();
    versions.sort_unstable();
    versions.dedup();

    std::iter::once(Choice::localized(None, "全部版本"))
        .chain(
            versions
                .into_iter()
                .rev()
                .map(|version| Choice::new(Some(version.to_owned()), version.to_owned())),
        )
        .collect()
}
