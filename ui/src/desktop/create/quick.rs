//! The quick sheet owns only its inputs. Catalog, compatibility checks, settings
//! and installation use the same wizard and request identities as the full editor.
mod sheet;

use super::*;
use crate::design_system::{
    Choice, InputEvent, InputState, SelectEvent, SelectFieldState, new_select,
};
use crate::desktop::{home::landscape, store};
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
    Scene(ItemId),
    Inspect(ItemId),
}

struct Fields {
    name: Entity<InputState>,
    version: Entity<SelectFieldState<String>>,
    loader: Entity<SelectFieldState<Loader>>,
    catalog: Option<Arc<[Version]>>,
    available: Vec<Loader>,
    error: Option<&'static str>,
}

impl Composer {
    fn fields(&mut self) -> Option<&mut Fields> {
        match &mut self.content {
            Content::Create(fields) => Some(fields),
            Content::Scene(_) | Content::Inspect(_) => None,
        }
    }
}

fn name_error(name: &str, instances: &[Instance]) -> Option<&'static str> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        Some(tr!("请输入实例名称。"))
    } else if instances
        .iter()
        .any(|i| i.name.trim().to_lowercase() == name)
    {
        Some(tr!("已有同名实例，请换一个名称。"))
    } else {
        None
    }
}

impl AppShell {
    pub(in crate::desktop) fn inspect_home(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.composer.is_some() || self.route != Route::Home {
            return;
        }
        let Some(item) = self.library.instance(id) else {
            return;
        };

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.home.composer = Some(Composer {
            content: Content::Inspect(id),
            world: landscape(item),
            previous: None,
            opened: Instant::now(),
            focus,
        });
        self.home_stats(Some(id), cx);
        cx.notify();
    }

    pub(in crate::desktop) fn compose_home(
        &mut self,
        target: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.composer.is_some() || self.route != Route::Home {
            return;
        }

        let focus = cx.focus_handle();
        let (content, world) = if let Some(id) = target {
            let Some(item) = self.library.instance(id) else {
                return;
            };

            focus.focus(window, cx);
            (Content::Scene(id), landscape(item))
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

            self.create_origin = Route::Home;
            self.wizard = Some(new_wizard(window, cx));
            self.load_game_versions(cx);

            let fields = self.quick_fields(window, cx);
            focus_text_on_desktop(&fields.name, &focus, window, cx);
            (Content::Create(fields), World::default())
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

    fn quick_fields(&self, window: &mut Window, cx: &mut Context<Self>) -> Fields {
        let name = input("为新世界取个名字", window, cx, |view, _| {
            if let Some(fields) = view.home.composer.as_mut().and_then(Composer::fields) {
                fields.error = None;
            }
        });
        cx.subscribe_in(&name, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.apply_quick(false, window, cx);
            }
        })
        .detach();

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
            && sheet.world != world
        {
            sheet.previous = Some((sheet.world, Instant::now()));
            sheet.world = world;
            cx.notify();
        }
    }

    fn apply_quick(&mut self, advanced: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &mut self.home.composer else {
            return;
        };
        let world = sheet.world;
        let fields = match &mut sheet.content {
            Content::Inspect(_) => return,
            Content::Scene(id) => {
                let Some(instance) = self.library.instance_mut(*id) else {
                    self.dismiss_composer(window, cx);
                    return;
                };

                if landscape(instance) != world {
                    if let Err(error) = store::save_home_scene(instance, world.key()) {
                        self.notify_error(tr_format!("保存地景失败：{error:#}", error = error), cx);
                        return;
                    }
                    instance.home_scene = Some(world.key().to_owned());
                }

                self.dismiss_composer(window, cx);
                return;
            }
            Content::Create(fields) => fields,
        };

        let name = fields.name.read(cx).value().trim().to_string();
        if !advanced && let Some(error) = name_error(&name, &self.library.instances) {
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
        wizard.home_scene = Some(world.key().to_owned());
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

    pub(in crate::desktop) fn dismiss_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(sheet) = self.home.composer.take() else {
            return false;
        };

        match sheet.content {
            Content::Create(_) => {
                self.wizard = None;
                self.home_create_focus.focus(window, cx);
            }
            Content::Scene(_) => self.page_focus.focus(window, cx),
            Content::Inspect(_) => self.home_details_focus.focus(window, cx),
        }
        cx.notify();
        true
    }
}
