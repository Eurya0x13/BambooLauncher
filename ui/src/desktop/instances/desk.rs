//! Instance library controls share the home toolbar's compact landscape layout.
use super::*;
use crate::design_system::SelectFieldState;
#[cfg(target_os = "android")]
use crate::desktop::staging::sheet_face;
use crate::desktop::staging::{filter_menu_with, search_shortcut};
#[cfg(not(target_os = "android"))]
use crate::desktop::staging::{line_width, toolbar_face};
use crate::desktop::widgets::menu::{Mark, Presentation};
#[cfg(not(target_os = "android"))]
use gpui_kit::FontWeight;
use gpui_kit::{KeyDownEvent, Pixels, base::GlobalState};
use std::rc::Rc;

impl AppShell {
    pub(in crate::desktop) fn instance_keys(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = e.keystroke.modifiers;
        if self.route != Route::Instances
            || self.home.composer.is_some()
            || self.overlay.is_some()
            || GlobalState::is_in_deferred_context(cx)
            || mods.control
            || mods.alt
            || mods.platform
            || e.keystroke.key != "/"
            || self.library.instances.is_empty()
        {
            return;
        }

        let query = self.instance_list.query.focus_handle(cx);
        if !query.is_focused(window) {
            query.focus(window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn instance_search(&self, width: Pixels, window: &mut Window, cx: &mut App) -> Div {
        let query = &self.instance_list.query;
        let compact = width < px(195.) * self.appearance.ui_scale();
        let placeholder = if compact {
            tr!("搜索")
        } else {
            tr!("搜索实例")
        };
        if query.read(cx).presentation().placeholder().as_ref() != placeholder {
            query.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }

        let hint = !cfg!(target_os = "android")
            && !query.focus_handle(cx).is_focused(window)
            && query.read(cx).value().is_empty();
        let background = palette(cx)
            .floating_surface()
            .opacity(self.appearance.workspace_surface_opacity());

        div()
            .relative()
            .w_full()
            .child(crate::design_system::search_field_on(
                "instance-query",
                tr!("搜索实例"),
                false,
                query,
                background,
                cx,
            ))
            .when(hint && !compact, |el| {
                el.child(search_shortcut(palette(cx)))
            })
    }

    pub(super) fn select_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let previous = self.instance_list.scope;
        if previous == scope {
            return;
        }

        #[cfg(not(target_os = "android"))]
        {
            self.page_motion = Some(PageMotion::between_tabs(previous as usize, scope as usize));
        }
        self.instance_list.scope = scope;
        self.instance_filter_changed(cx);
    }

    pub(super) fn scope_choices(updates: usize, short: bool) -> [(Scope, String); 3] {
        let all = if short {
            tr!("全部")
        } else {
            tr!("全部实例")
        };
        let updates_label = if cfg!(target_os = "android") {
            tr!("可更新")
        } else {
            tr!("模组更新")
        };
        let updates = if updates > 0 {
            format!("{updates_label} {updates}")
        } else {
            updates_label.to_owned()
        };

        [
            (Scope::All, all.to_owned()),
            (Scope::Favorites, tr!("已收藏").to_owned()),
            (Scope::Updates, updates),
        ]
    }

    /// The touch filter card shows the same four menus as full-width fields.
    #[cfg(target_os = "android")]
    pub(super) fn instance_filter_fields(&self, cx: &App) -> [Div; 4] {
        let list = &self.instance_list;
        let groups = &list.organizer;

        [
            sheet_menu(
                "instance-group-filter",
                tr!("实例分组"),
                &groups.filter,
                groups.groups.clone(),
                Presentation::Plain,
                cx,
            ),
            sheet_menu(
                "instance-version-filter",
                tr!("游戏版本"),
                &list.version,
                list.choices.versions.clone(),
                Presentation::Versions(Option::as_deref),
                cx,
            ),
            sheet_menu(
                "instance-loader-filter",
                tr!("Mod 加载器"),
                &list.loader,
                list.choices.loaders.clone(),
                Presentation::Icons(|choice| Mark::loader(choice.value)),
                cx,
            ),
            sheet_menu(
                "instance-order",
                tr!("排序"),
                &list.order,
                list.choices.orders.clone(),
                Presentation::Plain,
                cx,
            ),
        ]
    }

    /// Related filters stay close together. Sorting belongs at the trailing edge.
    #[cfg(not(target_os = "android"))]
    pub(super) fn library_controls(&self, span: Pixels, window: &Window, cx: &App) -> Div {
        let scale = self.appearance.ui_scale();
        let gap = SPACE_S2 * scale;
        let slot = (span - gap * 3.) / 4.;
        let filters = ToolbarFilters {
            scale,
            slot,
            window,
            cx,
        };
        let list = &self.instance_list;
        let groups = &list.organizer;
        let name = match groups.filter.read(cx).selected_value() {
            Some(organize::Filter::Group(name)) => Some(name.clone().into()),
            _ => None,
        };

        row()
            .gap(gap)
            .child(filters.menu(
                "instance-group-filter",
                tr!("实例分组"),
                &groups.filter,
                groups.groups.clone(),
                name,
                Presentation::Plain,
            ))
            .child(filters.menu(
                "instance-version-filter",
                tr!("游戏版本"),
                &list.version,
                list.choices.versions.clone(),
                None,
                Presentation::Versions(Option::as_deref),
            ))
            .child(filters.menu(
                "instance-loader-filter",
                tr!("Mod 加载器"),
                &list.loader,
                list.choices.loaders.clone(),
                None,
                Presentation::Icons(|choice| Mark::loader(choice.value)),
            ))
            .child(row().flex_1().min_w_0().justify_end().child(filters.menu(
                "instance-order",
                tr!("排序"),
                &list.order,
                list.choices.orders.clone(),
                None,
                Presentation::Plain,
            )))
    }
}

#[cfg(target_os = "android")]
fn sheet_menu<T: Clone + Default + PartialEq + 'static>(
    id: &'static str,
    title: &'static str,
    state: &Entity<SelectFieldState<T>>,
    options: Rc<[Choice<T>]>,
    presentation: Presentation<T>,
    cx: &App,
) -> Div {
    let current = state.read(cx).selected_value().cloned().unwrap_or_default();
    let text = options
        .iter()
        .find(|option| option.value == current)
        .map_or_else(|| title.into(), Choice::text);
    let face = sheet_face(id, text, current != T::default(), false, cx);

    filter_menu_with(id, title, face, options, current, state, presentation).w_full()
}

#[cfg(not(target_os = "android"))]
struct ToolbarFilters<'a> {
    scale: f32,
    slot: Pixels,
    window: &'a Window,
    cx: &'a App,
}

#[cfg(not(target_os = "android"))]
impl ToolbarFilters<'_> {
    fn menu<T: Clone + Default + PartialEq + 'static>(
        &self,
        id: &'static str,
        title: &'static str,
        state: &Entity<SelectFieldState<T>>,
        options: Rc<[Choice<T>]>,
        label: Option<gpui_kit::SharedString>,
        presentation: Presentation<T>,
    ) -> Div {
        let current = state
            .read(self.cx)
            .selected_value()
            .cloned()
            .unwrap_or_default();
        let text = label.unwrap_or_else(|| {
            options
                .iter()
                .find(|option| option.value == current)
                .map_or_else(|| title.into(), Choice::text)
        });
        let mut style = self.window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let label = line_width(&text, TEXT_BODY.size * self.scale, &style, self.window);
        let inset = SPACE_S2 * 2. + SPACE_S1 + ICON_COMPACT + STROKE_CONTROL * 2.;
        let width = (px(label.ceil()) + inset * self.scale).min(self.slot);
        let face = toolbar_face(id, text, current != T::default(), self.cx);

        filter_menu_with(id, title, face, options, current, state, presentation).w(width)
    }
}
