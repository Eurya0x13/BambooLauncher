//! Watch only the installed instance form. Wizard drafts and programmatic refreshes
//! of the Java and graphics choices must not write an installed instance.
use super::*;
use crate::design_system::InputEvent;
use std::time::Duration;

pub(super) fn watch(
    id: ItemId,
    form: &InstanceForm,
    window: &mut Window,
    cx: &mut Context<AppShell>,
) {
    form.game.on_confirm(window, cx, move |view, window, cx| {
        view.persist_instance_edits(id, window, cx);
    });

    let edit = move |view: &mut AppShell,
                     event: &InputEvent,
                     window: &mut Window,
                     cx: &mut Context<AppShell>| {
        match event {
            InputEvent::Change if view.route == Route::Detail(id) && view.detail.is_editing(id) => {
                view.schedule_instance_edits(id, window, cx);
            }
            InputEvent::Blur if view.detail.pending_edits.contains_key(&id) => {
                view.persist_instance_edits(id, window, cx);
            }
            _ => {}
        }
    };
    cx.subscribe_in(&form.name, window, move |v, _, event, w, cx| {
        edit(v, event, w, cx)
    })
    .detach();
    cx.subscribe_in(&form.game.args, window, move |v, _, event, w, cx| {
        edit(v, event, w, cx)
    })
    .detach();
}

impl AppShell {
    pub(super) fn instance_name_error(
        &self,
        instance: &Instance,
        form: &InstanceForm,
        cx: &App,
    ) -> Option<&'static str> {
        let value = form.name.read(cx).value();
        let name = value.trim();
        if name.is_empty() {
            return Some(tr!("请输入实例名称。"));
        }
        if name == instance.name || cfg!(target_os = "android") {
            return None;
        }
        self.detail
            .name_error(name, &self.library.instances, Some(instance.id))
    }

    fn schedule_instance_edits(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.persist_instance_edits(id, window, cx);
            });
        });
        self.detail.pending_edits.insert(id, task);
    }

    pub(in crate::desktop) fn flush_instance_edits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Route::Detail(id) = self.route
            && self.detail.pending_edits.contains_key(&id)
        {
            self.persist_instance_edits(id, window, cx);
        }
    }

    pub(in crate::desktop) fn persist_instance_edits(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail.pending_edits.remove(&id);
        if let Some(save) = self.detail.saving.get_mut(&id) {
            // Compare against the committed snapshot after this write, including
            // when the user has already reverted to the previous value.
            save.changed = true;
            return;
        }
        let Some(instance) = self.library.instance(id) else {
            return;
        };
        let Some(form) = self.detail.settings.get(&id) else {
            return;
        };
        if instance.directory.is_none() {
            return;
        }

        // An incomplete text field must not block unrelated controls.
        let name = if self.instance_name_error(instance, form, cx).is_some() {
            instance.name.clone()
        } else {
            form.name.read(cx).value().trim().to_owned()
        };
        let mut options = form.game.values(cx);
        if crate::minecraft::settings::jvm_arguments(
            options.jvm_args.as_deref().unwrap_or_default(),
        )
        .is_err()
        {
            options.jvm_args.clone_from(&instance.options.jvm_args);
        }
        if let Some(java) = &options.java
            && self
                .game_settings
                .java_error(java, form.game.required)
                .is_some()
        {
            options.java.clone_from(&instance.options.java);
        }
        let icon = form.icon.selected.clone();
        if name == instance.name && options == instance.options && icon == instance.icon {
            return;
        }
        if self.instance_busy(id) {
            self.schedule_instance_edits(id, window, cx);
            return;
        }
        self.write_instance_settings(
            id,
            name.clone(),
            move |target| {
                target.save(&name, &options, &icon)?;
                Ok((name, options, icon))
            },
            move |view, (name, options, icon), _, cx| {
                if let Some(instance) = view.library.instance_mut(id) {
                    instance.name = name;
                    instance.options = options;
                    instance.icon = icon;
                    cx.notify();
                }
            },
            window,
            cx,
        );
    }
}
