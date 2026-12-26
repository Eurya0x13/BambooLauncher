#[macro_use]
extern crate bamboo_i18n;

pub mod export;
pub mod organize;
pub mod rows;

use bamboo_design::design_system::{Choice, InputState, SelectFieldState};
use bamboo_ui_model::{
    catalog::Loader,
    model::{Instance, ItemId},
};
use bamboo_ui_widgets::reset_scroll;
use gpui_kit::{App, Entity, FocusHandle, Focusable as _, UniformListScrollHandle, Window};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Favorites,
    Updates,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Default,
    Name,
    Recent,
    Version,
}

/// Keep the toolbar menus in sync with the select fields on both platforms.
pub struct LibraryChoices {
    pub versions: std::rc::Rc<[Choice<Option<String>>]>,
    pub loaders: std::rc::Rc<[Choice<Option<Loader>>]>,
    pub orders: std::rc::Rc<[Choice<Order>]>,
}

pub struct InstanceList {
    pub choices: LibraryChoices,
    #[cfg(not(target_os = "android"))]
    pub page_anchor: usize,
    pub scope: Scope,
    pub order: Entity<SelectFieldState<Order>>,
    pub organizer: organize::Organizer,
    pub query: Entity<InputState>,
    pub version: Entity<SelectFieldState<Option<String>>>,
    pub loader: Entity<SelectFieldState<Option<Loader>>>,
    pub grid_scroll: UniformListScrollHandle,
    pub create_focus: FocusHandle,
    pub export_focus: FocusHandle,
    pub row_focus: HashMap<ItemId, FocusHandle>,
    pub multi_select: bool,
    /// The touch library keeps its menus in a card over the results.
    #[cfg(target_os = "android")]
    pub filters_open: bool,
    pub selected: HashSet<ItemId>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub deduplicating: bool,
}

impl InstanceList {
    pub fn reset_scroll(&self) {
        reset_scroll(&self.grid_scroll.0.borrow().base_handle);
    }

    pub fn filter<'a>(&'a self, cx: &'a App) -> impl Fn(&Instance) -> bool + 'a {
        let query = self.query.read(cx).value().trim().to_lowercase();
        let terms: Vec<_> = query.split_whitespace().map(str::to_owned).collect();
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
                && match self.scope {
                    Scope::All => true,
                    Scope::Favorites => self
                        .organizer
                        .matches(instance.id, Some(&organize::Filter::Favorites)),
                    Scope::Updates => instance.has_mod_updates(),
                }
                && (terms.is_empty() || {
                    let group = self
                        .organizer
                        .entries
                        .get(&instance.id)
                        .map_or("", |entry| entry.tags.group.as_str());
                    let text = format!(
                        "{} {} {} {}",
                        instance.name,
                        instance.version,
                        instance.loader.label(),
                        group
                    )
                    .to_lowercase();
                    terms.iter().all(|term| text.contains(term))
                })
        }
    }

    pub fn refresh(&mut self, instances: &[Instance], window: &mut Window, cx: &mut App) {
        self.organizer.refresh(instances, window, cx);
        self.row_focus
            .retain(|id, _| self.organizer.entries.contains_key(id));
        self.selected.retain(|id| self.row_focus.contains_key(id));

        for item in instances {
            self.row_focus
                .entry(item.id)
                .or_insert_with(|| cx.focus_handle());
        }

        let versions = version_choices(instances);
        self.choices.versions = versions.clone().into();
        self.version
            .update(cx, |state, cx| state.set_items(versions, window, cx));

        if self.version.read(cx).selected_value().is_none() {
            self.version
                .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        }
    }

    pub fn filters_active(&self, cx: &App) -> bool {
        self.scope != Scope::All
            || !self.query.read(cx).value().trim().is_empty()
            || self.filter_count(cx) > 0
    }

    /// Changed menus: group, version, loader and order. The search and scope stay in view.
    pub fn filter_count(&self, cx: &App) -> usize {
        let group = self
            .organizer
            .filter
            .read(cx)
            .selected_value()
            .is_some_and(|value| value != &organize::Filter::All);
        let version = self
            .version
            .read(cx)
            .selected_value()
            .is_some_and(Option::is_some);
        let loader = self
            .loader
            .read(cx)
            .selected_value()
            .is_some_and(Option::is_some);
        let order = self
            .order
            .read(cx)
            .selected_value()
            .is_some_and(|value| *value != Order::Default);

        [group, version, loader, order]
            .into_iter()
            .filter(|active| *active)
            .count()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut App) {
        self.scope = Scope::All;
        self.query
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_filters(window, cx);

        if !cfg!(target_os = "android") {
            self.query.focus_handle(cx).focus(window, cx);
        }
    }

    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut App) {
        self.order.update(cx, |state, cx| {
            state.set_selected_value(&Order::Default, window, cx)
        });
        self.organizer.filter.update(cx, |state, cx| {
            state.set_selected_value(&organize::Filter::All, window, cx)
        });
        self.version
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.loader
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.reset_scroll();
    }
}

pub fn version_choices(instances: &[Instance]) -> Vec<Choice<Option<String>>> {
    let mut versions: Vec<_> = instances.iter().map(|item| item.version.as_str()).collect();
    versions.sort_unstable();
    versions.dedup();

    std::iter::once(Choice::localized(None, "版本"))
        .chain(
            versions
                .into_iter()
                .rev()
                .map(|version| Choice::new(Some(version.to_owned()), version.to_owned())),
        )
        .collect()
}
