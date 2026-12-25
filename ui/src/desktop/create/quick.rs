//! The quick sheet owns only its inputs. Catalog, compatibility checks, settings
//! and installation use the same wizard and request identities as the full editor.
mod sheet;
pub(super) use sheet::short;

use super::*;
use crate::design_system::{
    Choice, InputEvent, InputState, SelectEvent, SelectFieldState, new_select,
};
use crate::desktop::home::landscape;
use bamboo_ui_home::terrain::World;
use gpui_kit::{AppContext as _, Entity, FocusHandle, Focusable as _};
use std::time::Instant;

pub(in crate::desktop) struct Composer {
    content: Content,
    focus: FocusHandle,
    world: World,
    previous: Option<(World, Instant)>,
    opened: Instant,
}

enum Content {
    Create(Fields),
    Edit {
        id: ItemId,
        name: Entity<InputState>,
        error: Option<&'static str>,
    },
    #[cfg(target_os = "android")]
    Inspect(ItemId),
    Landscape {
        id: ItemId,
        image: Option<Arc<gpui_kit::RenderImage>>,
    },
}

struct Fields {
    island: World,
    name: Entity<InputState>,
    version: Entity<SelectFieldState<String>>,
    loader: Entity<SelectFieldState<Loader>>,
    catalog: Option<Arc<[Version]>>,
    available: Vec<Loader>,
    error: Option<&'static str>,
}

impl Composer {
    fn fields(&mut self) -> Option<&mut Fields> {
        if let Content::Create(fields) = &mut self.content {
            Some(fields)
        } else {
            None
        }
    }
}

fn can_compose(route: Route, target: Option<ItemId>, busy: bool) -> bool {
    if target.is_some() && busy {
        return false;
    }
    match route {
        Route::Home | Route::Instances => true,
        Route::Detail(id) => !cfg!(target_os = "android") && target == Some(id),
        _ => false,
    }
}

impl crate::desktop::instances::InstanceDetail {
    pub(in crate::desktop) fn name_error(
        &self,
        name: &str,
        instances: &[Instance],
        except: Option<ItemId>,
    ) -> Option<&'static str> {
        let pending = self
            .saving
            .iter()
            .map(|(&id, save)| (id, save.name.as_str()));
        check_name(name, instances, pending, except)
    }
}

fn check_name<'a>(
    name: &str,
    instances: &'a [Instance],
    pending: impl Iterator<Item = (ItemId, &'a str)>,
    except: Option<ItemId>,
) -> Option<&'static str> {
    let name = name.trim().to_lowercase();
    // Both names stay reserved until a rename succeeds or fails.
    let stored = instances.iter().map(|i| (i.id, i.name.as_str()));
    if name.is_empty() {
        Some(tr!("请输入实例名称。"))
    } else if stored
        .chain(pending)
        .any(|(id, other)| Some(id) != except && other.trim().to_lowercase() == name)
    {
        Some(tr!("已有同名实例，请换一个名称。"))
    } else {
        None
    }
}

impl AppShell {
    pub(in crate::desktop) fn inspect_landscape(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.composer.is_some() || self.route != Route::Instances {
            return;
        }
        let Some(item) = self.library.instance(id) else {
            return;
        };

        let world = landscape(item);
        let opened = Instant::now();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.home.composer = Some(Composer {
            content: Content::Landscape { id, image: None },
            world,
            previous: None,
            opened,
            focus,
        });
        cx.notify();

        let night = crate::desktop::home::night(cx);
        let job = cx
            .background_executor()
            .spawn(async move { bamboo_ui_home::thumbnail::closeup(world, night) });
        cx.spawn(async move |shell, cx| {
            let result = job.await;
            let _ = shell.update(cx, |view, cx| {
                if let Some(sheet) = &mut view.home.composer
                    && sheet.opened == opened
                    && let Content::Landscape { image, .. } = &mut sheet.content
                {
                    *image = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desktop) fn compose_home(
        &mut self,
        target: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let busy = target.is_some_and(|id| self.instance_busy(id));
        if self.home.composer.is_some() || !can_compose(self.route, target, busy) {
            return;
        }

        let focus = cx.focus_handle();
        let (content, world) = if let Some(id) = target {
            let Some(item) = self.library.instance(id) else {
                return;
            };

            // Edit a separate input so cancelling leaves the settings draft untouched.
            let draft = self
                .detail
                .settings
                .get(&id)
                .filter(|_| self.route == Route::Detail(id));
            let value = draft.map_or_else(
                || item.name.clone(),
                |form| form.name.read(cx).value().to_string(),
            );
            let name = Self::quick_name("实例名称", window, cx);
            name.update(cx, |field, cx| field.set_value(value, window, cx));
            focus_text_on_desktop(&name, &focus, window, cx);
            (
                Content::Edit {
                    id,
                    name,
                    error: None,
                },
                landscape(item),
            )
        } else {
            // Never discard a draft that was left in the full editor.
            if self
                .wizard
                .as_ref()
                .is_some_and(|w| w.loader_change.is_none())
            {
                self.open_create(window, cx);
                return;
            }

            self.create_origin = self.route;
            self.wizard = Some(new_wizard(window, cx));
            self.load_game_versions(window, cx);

            let island = self.draft_island();
            let fields = self.quick_fields(island, window, cx);
            focus_text_on_desktop(&fields.name, &focus, window, cx);
            (Content::Create(fields), island)
        };

        self.home.composer = Some(Composer {
            content,
            focus,
            world,
            previous: None,
            opened: Instant::now(),
        });
        cx.notify();
    }

    fn quick_name(
        hint: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let name = input(hint, window, cx, |view, _| {
            if let Some(sheet) = &mut view.home.composer {
                match &mut sheet.content {
                    Content::Edit { error, .. } => *error = None,
                    Content::Create(fields) => fields.error = None,
                    Content::Landscape { .. } => {}
                    #[cfg(target_os = "android")]
                    Content::Inspect(_) => {}
                }
            }
        });
        cx.subscribe_in(&name, window, |view, source, event, window, cx| {
            let active = match view.home.composer.as_ref().map(|sheet| &sheet.content) {
                Some(Content::Edit { name, .. }) => name,
                Some(Content::Create(fields)) => &fields.name,
                _ => return,
            };
            if source.entity_id() == active.entity_id()
                && matches!(event, InputEvent::PressEnter { .. })
            {
                view.apply_quick(false, window, cx);
            }
        })
        .detach();

        name
    }

    fn quick_fields(&self, island: World, window: &mut Window, cx: &mut Context<Self>) -> Fields {
        let name = Self::quick_name("为新世界取个名字", window, cx);
        let version = cx.new(|cx| {
            SelectFieldState::new(Vec::<Choice<String>>::new(), None, window, cx).searchable(true)
        });
        cx.subscribe_in(&version, window, |view, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(id)) = event {
                view.quick_version(id, window, cx);
            }
        })
        .detach();

        let loader = new_select(Vec::new(), Loader::Vanilla, window, cx);
        cx.subscribe(&loader, |view, _, event, cx| {
            if let SelectEvent::Confirm(Some(value)) = event
                && let Some(wizard) = &mut view.wizard
                && wizard.loader_available(*value)
            {
                wizard.choose_loader(*value);
                cx.notify();
            }
        })
        .detach();

        Fields {
            island,
            name,
            version,
            loader,
            catalog: None,
            available: Vec::new(),
            error: None,
        }
    }

    pub(in crate::desktop) fn sync_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fields) = self.home.composer.as_mut().and_then(Composer::fields) else {
            return;
        };

        // A disk preview may be replaced by the network catalog while the user
        // is typing. Preserve their version if the refreshed catalog contains it.
        if let VersionCatalog::Ready(games) | VersionCatalog::Cached(_, games) = &self.game_versions
            && fields
                .catalog
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, games))
        {
            let current = self.wizard.as_ref().and_then(|w| w.game.as_ref());
            let versions: Vec<_> = games
                .iter()
                .filter(|v| version_kind(v) == VersionKind::Release)
                .map(|v| Choice::new(v.id.clone(), v.id.clone()))
                .collect();
            let selected = current
                .and_then(|game| versions.iter().find(|v| v.value == game.id))
                .or_else(|| versions.first())
                .map(|v| v.value.clone());

            fields.catalog = Some(games.clone());
            fields.version.update(cx, |field, cx| {
                field.set_items(versions, window, cx);
                if let Some(id) = &selected {
                    field.set_selected_value(id, window, cx);
                }
            });
            if let Some(id) = selected {
                self.quick_version(&id, window, cx);
            }
        }

        self.sync_loaders(window, cx);
    }

    fn quick_version(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.home.composer.as_mut().and_then(Composer::fields) else {
            return;
        };
        let game = fields
            .catalog
            .iter()
            .flat_map(|list| list.iter())
            .find(|v| v.id == id);
        let (Some(game), Some(wizard)) = (game, &mut self.wizard) else {
            return;
        };
        if wizard.game.as_ref().is_some_and(|old| old.id == id) {
            return;
        }

        fields.available.clear();
        wizard.choose_game(game);
        wizard.choose_loader(Loader::Vanilla);
        wizard.step = Step::Loader;

        self.load_required_java(window, cx);
        self.load_loader_versions(cx);
        cx.notify();
    }

    fn sync_loaders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.home.composer.as_mut().and_then(Composer::fields) else {
            return;
        };
        let Some(wizard) = &self.wizard else {
            return;
        };

        let available = Loader::installable().filter(|l| wizard.loader_available(*l));
        if available.eq(fields.available.iter().copied()) {
            return;
        }

        fields.available = Loader::installable()
            .filter(|l| wizard.loader_available(*l))
            .collect();
        let choices = fields
            .available
            .iter()
            .map(|&l| Choice::new(l, l.label()))
            .collect();
        fields.loader.update(cx, |field, cx| {
            field.set_items(choices, window, cx);
            field.set_selected_value(&wizard.loader, window, cx);
        });
    }

    fn choose_world(&mut self, world: World, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.home.composer
            && matches!(sheet.content, Content::Create(_))
            && sheet.world != world
        {
            sheet.previous = Some((sheet.world, Instant::now()));
            sheet.world = world;
            cx.notify();
        }
    }

    fn apply_quick(&mut self, advanced: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A save or launch can start while the editor is open. Keep its draft for retry.
        if let Some(Composer {
            content: Content::Edit { id, .. },
            ..
        }) = &self.home.composer
            && !can_compose(self.route, Some(*id), self.instance_busy(*id))
        {
            self.notify_warning(tr!("请等待该实例的游戏和任务结束。"), cx);
            return;
        }

        let Some(sheet) = &mut self.home.composer else {
            return;
        };
        let world = sheet.world;
        let fields = match &mut sheet.content {
            #[cfg(target_os = "android")]
            Content::Inspect(_) => return,
            Content::Landscape { .. } => return,
            Content::Edit { id, name, error } => {
                let value = name.read(cx).value().trim().to_owned();
                *error = self
                    .detail
                    .name_error(&value, &self.library.instances, Some(*id));
                if error.is_some() {
                    name.focus_handle(cx).focus(window, cx);
                    cx.notify();
                    return;
                }
                let id = *id;
                let editor = name.clone();
                self.rename_from_sheet(id, editor, value, window, cx);
                return;
            }
            Content::Create(fields) => fields,
        };

        let name = fields.name.read(cx).value().trim().to_string();
        if !advanced
            && let Some(error) = self.detail.name_error(&name, &self.library.instances, None)
        {
            fields.error = Some(error);
            fields.name.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }

        let Some(wizard) = &mut self.wizard else {
            return;
        };
        let ready = wizard.step == Step::Loader && wizard.can_advance(&self.game_settings, cx);
        if !advanced && !ready {
            return;
        }

        wizard.draft_name = (!name.is_empty()).then_some(name);
        wizard.home_scene = Some(world.key());
        self.home.composer = None;
        if ready {
            self.change_wizard_step(Step::Loader, StepAction::Select, window, cx);
        }

        let can_install = self
            .wizard
            .as_ref()
            .is_some_and(|w| w.step == Step::Settings && w.can_advance(&self.game_settings, cx));
        if advanced || !can_install {
            self.open_create(window, cx);
        } else {
            self.page_focus.focus(window, cx);
            self.change_wizard_step(Step::Settings, StepAction::Create, window, cx);
        }
        cx.notify();
    }

    fn rename_from_sheet(
        &mut self,
        id: ItemId,
        editor: Entity<InputState>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            self.dismiss_composer(window, cx);
            return;
        };
        let old = &instance.name;
        let draft = self
            .detail
            .settings
            .get(&id)
            .map(|form| form.name.read(cx).value().to_string())
            .filter(|name| self.route == Route::Detail(id) || name == old);

        // A rename changes only the name, even if the settings draft also has a new icon.
        let commit =
            move |view: &mut Self, value: String, window: &mut Window, cx: &mut Context<Self>| {
                let Some(instance) = view.library.instance_mut(id) else {
                    return;
                };

                if let Some(form) = view.detail.settings.get(&id) {
                    let expected = draft.as_ref().unwrap_or(&instance.name);
                    if form.name.read(cx).value().as_ref() == expected {
                        form.name.update(cx, |field, cx| {
                            field.set_value(value.clone(), window, cx);
                        });
                    }
                }

                instance.name = value;
                if let Some(Composer {
                    content: Content::Edit { name, .. },
                    ..
                }) = &view.home.composer
                    && *name == editor
                    && name.read(cx).value().trim() == instance.name
                {
                    view.dismiss_composer(window, cx);
                }
            };

        if old == &value {
            commit(self, value, window, cx);
            return;
        }

        self.write_instance_settings(
            id,
            value.clone(),
            move |target| {
                target.rename(&value)?;
                Ok(value)
            },
            commit,
            window,
            cx,
        );
    }

    pub(in crate::desktop) fn dismiss_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(sheet) = self.home.composer.take() else {
            return false;
        };

        if let Content::Landscape {
            image: Some(image), ..
        } = &sheet.content
        {
            let _ = window.drop_image(image.clone());
        }
        match sheet.content {
            Content::Create(_) => {
                self.wizard = None;
                let focus = if self.route == Route::Instances {
                    &self.instance_list.create_focus
                } else {
                    &self.home_create_focus
                };
                focus.focus(window, cx);
            }
            Content::Edit { id, .. } | Content::Landscape { id, .. }
                if self.route == Route::Instances =>
            {
                let focus = self
                    .instance_list
                    .row_focus
                    .get(&id)
                    .unwrap_or(&self.page_focus);
                focus.focus(window, cx);
            }
            Content::Edit { .. } | Content::Landscape { .. } => self.page_focus.focus(window, cx),
            #[cfg(target_os = "android")]
            Content::Inspect(_) => self.home_details_focus.focus(window, cx),
        }
        cx.notify();
        true
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn detail_only_opens_the_current_instance_editor() {
        let page = Route::Detail(42);
        assert!(can_compose(page, Some(42), false));
        assert!(!can_compose(page, Some(16), false));
        assert!(!can_compose(page, None, false));
        assert!(can_compose(Route::Instances, None, false));
        assert!(can_compose(Route::Home, Some(42), false));
    }

    #[test]
    fn edit_cannot_submit_again_while_its_instance_is_busy() {
        for route in [Route::Detail(42), Route::Home, Route::Instances] {
            assert!(!can_compose(route, Some(42), true));
            assert!(can_compose(route, Some(42), false));
        }
    }

    #[test]
    fn rename_reserves_both_names_for_other_editors_and_creation() {
        let stored = [Instance::new(
            7,
            "Alder".into(),
            "1.21".into(),
            Loader::Vanilla,
            None,
        )];
        let pending = [(7, "BIRCH")];
        for name in [" alder ", " Birch "] {
            for except in [None, Some(9)] {
                assert!(check_name(name, &stored, pending.into_iter(), except).is_some());
            }
            assert!(check_name(name, &stored, pending.into_iter(), Some(7)).is_none());
        }
        assert!(check_name("  ", &stored, pending.into_iter(), Some(7)).is_some());
    }

    #[test]
    fn finished_rename_releases_only_the_name_not_on_disk() {
        let mut stored = [Instance::new(
            7,
            "Alder".into(),
            "1.21".into(),
            Loader::Vanilla,
            None,
        )];
        let free = |name, instances: &[Instance]| {
            check_name(name, instances, std::iter::empty(), Some(9)).is_none()
        };
        // Failed write: the original name remains in the library.
        assert!(!free("alder", &stored));
        assert!(free("birch", &stored));

        stored[0].name = "Birch".into();
        assert!(free("alder", &stored));
        assert!(!free("birch", &stored));
    }
}
