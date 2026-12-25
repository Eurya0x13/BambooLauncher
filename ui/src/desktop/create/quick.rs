//! Rename an existing instance or inspect its landscape.
mod sheet;

use super::*;
use crate::design_system::{InputEvent, InputState};
use crate::desktop::home::landscape;
use bamboo_ui_home::terrain::World;
use gpui_kit::{Entity, FocusHandle, Focusable as _};
use std::time::Instant;

pub(in crate::desktop) struct Composer {
    content: Content,
    focus: FocusHandle,
    world: World,
    opened: Instant,
}

enum Content {
    Edit {
        id: ItemId,
        name: Entity<InputState>,
        error: Option<&'static str>,
    },
    Landscape {
        id: ItemId,
        image: Option<Arc<gpui_kit::RenderImage>>,
    },
}

fn can_edit(route: Route, target: ItemId, busy: bool) -> bool {
    if busy {
        return false;
    }
    match route {
        Route::Home | Route::Instances => true,
        Route::Detail(id) => !cfg!(target_os = "android") && target == id,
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
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.composer.is_some() || !can_edit(self.route, id, self.instance_busy(id)) {
            return;
        }

        let focus = cx.focus_handle();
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
        let name = Self::quick_name(window, cx);
        name.update(cx, |field, cx| field.set_value(value, window, cx));
        focus_text_on_desktop(&name, &focus, window, cx);
        self.home.composer = Some(Composer {
            content: Content::Edit {
                id,
                name,
                error: None,
            },
            focus,
            world: landscape(item),
            opened: Instant::now(),
        });
        cx.notify();
    }

    fn quick_name(window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let name = input("实例名称", window, cx, |view, _| {
            if let Some(Composer {
                content: Content::Edit { error, .. },
                ..
            }) = &mut view.home.composer
            {
                *error = None;
            }
        });
        cx.subscribe_in(&name, window, |view, source, event, window, cx| {
            let active = match view.home.composer.as_ref().map(|sheet| &sheet.content) {
                Some(Content::Edit { name, .. }) => name,
                _ => return,
            };
            if source.entity_id() == active.entity_id()
                && matches!(event, InputEvent::PressEnter { .. })
            {
                view.submit_rename(window, cx);
            }
        })
        .detach();

        name
    }

    fn submit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Composer {
            content: Content::Edit { id, name, .. },
            ..
        }) = &self.home.composer
        else {
            return;
        };

        // A save or launch can start while the editor is open. Keep its draft for retry.
        let id = *id;
        if !can_edit(self.route, id, self.instance_busy(id)) {
            self.notify_warning(tr!("请等待该实例的游戏和任务结束。"), cx);
            return;
        }

        let value = name.read(cx).value().trim().to_owned();
        if let Some(message) = self
            .detail
            .name_error(&value, &self.library.instances, Some(id))
        {
            name.focus_handle(cx).focus(window, cx);
            if let Some(Composer {
                content: Content::Edit { error, .. },
                ..
            }) = &mut self.home.composer
            {
                *error = Some(message);
            }
            cx.notify();
            return;
        }

        self.rename_from_sheet(id, name.clone(), value, window, cx);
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
        assert!(can_edit(page, 42, false));
        assert!(!can_edit(page, 16, false));
        assert!(can_edit(Route::Instances, 42, false));
        assert!(can_edit(Route::Home, 42, false));
    }

    #[test]
    fn edit_cannot_submit_again_while_its_instance_is_busy() {
        for route in [Route::Detail(42), Route::Home, Route::Instances] {
            assert!(!can_edit(route, 42, true));
            assert!(can_edit(route, 42, false));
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
