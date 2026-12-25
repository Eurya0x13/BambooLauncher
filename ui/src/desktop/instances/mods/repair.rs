use super::{
    AppShell, ButtonVariant, Context, Instance, ItemId, Route, Window, diagnostics, modrinth, store,
};

impl AppShell {
    pub(super) fn find_repair(
        &mut self,
        id: ItemId,
        index: usize,
        target: diagnostics::RepairTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.detail.mods.repair.is_some() || self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(directory) = instance.content_directory() else {
            return;
        };

        let request = modrinth::RepairRequest {
            directory: directory.to_owned(),
            game: instance.version.clone(),
            loader: instance.loader,
            build: instance.build.clone(),
            target,
            installed: instance
                .mods
                .iter()
                .map(|m| modrinth::InstalledMod {
                    record: m.record.clone(),
                    enabled: m.enabled,
                })
                .collect(),
        };
        let job = match crate::minecraft::Job::start_repair(request) {
            Ok(job) => job,
            Err(e) => {
                self.notify_error(format!("{e:#}"), cx);
                return;
            }
        };

        let task = cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                if let Some(done) = job.result() {
                    break done;
                }

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.detail.mods.repair = None;
                cx.notify();

                if view.route != Route::Detail(id)
                    || view.detail.mods.audit.is_none()
                    || view.overlay.is_some()
                {
                    return;
                }

                match result {
                    Err(e) => view.notify_error(format!("{e:#}"), cx),
                    Ok(plan) => view.review_repair(id, plan, window, cx),
                }
            });
        });
        self.detail.mods.repair = Some((index, task));
        cx.notify();
    }

    fn review_repair(
        &mut self,
        id: ItemId,
        plan: modrinth::PreparedRepair,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let mut lines = Vec::new();

        if cfg!(target_os = "android") && instance.shared_directory.is_some() {
            lines.push(tr!("该实例使用共享游戏目录。请核对其中的文件。").to_owned());
        }

        for (index, file) in plan.files().iter().enumerate() {
            let new = &file.record;
            if index == 0
                && let Some((old, version)) = plan.original()
            {
                if !cfg!(target_os = "android") {
                    let title = tr_format!("替换「{}」", new.name);
                    lines.push(format!(
                        "{title}\n{version} → {}\n{} → {}",
                        new.version, old.filename, new.filename
                    ));
                    continue;
                }
                lines.push(tr_format!(
                    "替换 {} {} → {} - {} → {}",
                    new.name,
                    version,
                    new.version,
                    old.filename,
                    new.filename
                ));
            } else if !cfg!(target_os = "android") {
                lines.push(format!(
                    "{} · {} {}\n{}",
                    tr!("添加"),
                    new.name,
                    new.version,
                    new.filename
                ));
            } else {
                lines.push(tr_format!(
                    "新增 {} {} - {}",
                    new.name,
                    new.version,
                    new.filename
                ));
            }
        }

        let (description, button, variant) = if instance.pack.is_some() {
            (
                tr_format!(
                    "修复「{}」会更改整合包中的模组，可能导致崩溃或存档加载异常。是否继续？",
                    instance.name
                ),
                tr!("仍要修复"),
                ButtonVariant::Warning,
            )
        } else {
            (
                tr_format!("将以下变更应用到「{}」并重新检查依赖？", instance.name),
                tr!("确认修复"),
                ButtonVariant::Primary,
            )
        };

        self.confirm(
            tr!("修复模组依赖"),
            super::shared_warning(instance, description),
            lines,
            button,
            variant,
            window,
            cx,
            move |view, window, cx| view.apply_repair(id, plan, window, cx),
        );
    }

    fn apply_repair(
        &mut self,
        id: ItemId,
        plan: modrinth::PreparedRepair,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            self.notify_error(tr!("修复前请先结束实例的其他任务"), cx);
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(directory) = instance.content_directory().map(std::path::Path::to_owned) else {
            return;
        };

        if !plan.matches(
            &directory,
            &instance.version,
            instance.loader,
            instance.build.as_deref(),
        ) {
            self.notify_error(tr!("依赖检查结果已变化，请重新检查"), cx);
            return;
        }

        self.repairing.insert(directory.clone());
        let dest = directory.clone();
        let commit = cx
            .background_executor()
            .spawn(async move { store::commit_mod_repair(&dest, plan) });
        cx.spawn_in(window, async move |view, cx| {
            let result = commit.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.repairing.remove(&directory);
                cx.notify();

                if let Err(e) = result {
                    view.notify_error(format!("{e:#}"), cx);
                    return;
                }

                if view
                    .library
                    .instance(id)
                    .and_then(Instance::content_directory)
                    != Some(directory.as_path())
                {
                    return;
                }

                store::reload_instance_contents(&mut view.library, id);
                view.sync_shared_content(id, window, cx);
                view.prune_mod_selection(cx);
                view.check_mod_updates(id, true, cx);

                if view.route == Route::Detail(id) && view.detail.mods.audit.is_some() {
                    view.audit_mods(id, cx);
                    view.notify_success(tr!("修复已应用，正在复检"), cx);
                } else {
                    view.notify_success(tr!("修复已应用"), cx);
                }
            });
        })
        .detach();
        cx.notify();
    }
}
