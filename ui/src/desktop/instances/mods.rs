mod panel;
mod repair;

use std::collections::HashSet;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, ParentElement as _, Styled as _, Task, Window, div, px,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, InputState, StatusTone, palette, status,
        tokens::*,
    },
    minecraft::{
        diagnostics::{self, Audit, Problem},
        modrinth,
    },
};

use crate::desktop::{
    app_shell::{AppShell, Route},
    model::{InstalledMod, Instance, ItemId, ModCheckResult, ModCheckState, ModUpdates},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, input, muted, reset_scroll, row},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ModFilter {
    #[default]
    All,
    Enabled,
    Disabled,
    Updates,
}

impl ModFilter {
    const ALL: [(Self, &'static str); 4] = [
        (Self::All, "全部"),
        (Self::Enabled, "已启用"),
        (Self::Disabled, "已停用"),
        (Self::Updates, "可更新"),
    ];

    fn includes(self, item: &InstalledMod, has_update: bool) -> bool {
        match self {
            Self::All => true,
            Self::Enabled => item.enabled,
            Self::Disabled => !item.enabled,
            Self::Updates => has_update,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ModAction {
    Enable,
    Disable,
    Update,
    Remove,
}

#[derive(Clone, Copy)]
pub(super) enum ModRequest {
    One(ModAction, ItemId),
    Selection(ModAction),
    VisibleUpdates,
}

impl ModAction {
    const ALL: [(Self, &'static str, &'static str, &'static str); 4] = [
        (Self::Enable, "enable-mods", "启用", "批量启用"),
        (Self::Disable, "disable-mods", "停用", "批量停用"),
        (Self::Update, "update-mods", "更新", "批量更新"),
        (Self::Remove, "remove-mods", "移除", "批量移除"),
    ];

    fn applies(self, item: &InstalledMod, updates: &ModUpdates) -> bool {
        match self {
            Self::Enable => !item.enabled,
            Self::Disable => item.enabled,
            Self::Update => updates.available(item).is_some(),
            Self::Remove => true,
        }
    }
}

enum AuditPage {
    Scanning(Task<()>),
    Ready(Result<Audit, String>),
}

pub(super) struct ModPage {
    pub(super) browse_focus: FocusHandle,
    query: Entity<InputState>,
    list_scroll: gpui_kit::UniformListScrollHandle,
    filter: ModFilter,
    selected: HashSet<ItemId>,
    /// The panel shows check boxes only while several mods are being chosen.
    picking: bool,
    audit: Option<AuditPage>,
    repair: Option<(usize, Task<()>)>,
    source_lookup: Option<(ItemId, Task<()>)>,
}

impl ModPage {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let query = input(
            "搜索模组名称、版本或文件名",
            window,
            cx,
            |view, cx| {
                view.prune_mod_selection(cx);
                reset_scroll(&view.detail.scroll);
                view.detail
                    .mods
                    .list_scroll
                    .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
            },
        );

        Self {
            browse_focus: cx.focus_handle(),
            query,
            list_scroll: gpui_kit::UniformListScrollHandle::new(),
            filter: ModFilter::All,
            selected: HashSet::new(),
            picking: false,
            audit: None,
            repair: None,
            source_lookup: None,
        }
    }

    pub(super) fn reset(&mut self, window: &mut Window, cx: &mut App) {
        self.query
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.list_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.source_lookup = None;
        self.audit = None;
        self.repair = None;
        self.filter = ModFilter::All;
        self.selected.clear();
        self.picking = false;
    }

    fn visible_indexed<'a>(
        &self,
        instance: &'a Instance,
        cx: &App,
    ) -> Vec<(usize, &'a InstalledMod)> {
        let query = self.query.read(cx).value().trim().to_lowercase();

        instance
            .mods
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let updates = &instance.mod_updates;
                let available =
                    self.filter == ModFilter::Updates && updates.available(item).is_some();
                if !self.filter.includes(item, available) {
                    return false;
                }
                let record = &item.record;
                if query.is_empty() || record.name.to_lowercase().contains(&query) {
                    return true;
                }
                record.filename.to_lowercase().contains(&query)
                    || record.version.to_lowercase().contains(&query)
                    || updates.identified(item).is_some_and(|info| {
                        info.current.version_number.to_lowercase().contains(&query)
                    })
            })
            .collect()
    }

    fn visible<'a>(&self, instance: &'a Instance, cx: &App) -> Vec<&'a InstalledMod> {
        self.visible_indexed(instance, cx)
            .into_iter()
            .map(|(_, item)| item)
            .collect()
    }
}

fn shared_warning(instance: &Instance, mut message: String) -> String {
    if !cfg!(target_os = "android") && instance.shared_directory.is_some() {
        message.push('\n');
        message.push_str(tr!("该实例使用共享目录，文件变动会影响其他共享实例。"));
    }
    message
}

impl AppShell {
    pub(in crate::desktop) fn check_mod_updates(
        &mut self,
        id: ItemId,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance_mut(id) else {
            return;
        };

        let Some(directory) = instance.content_directory().map(std::path::Path::to_owned) else {
            return;
        };

        let updates = &mut instance.mod_updates;

        if instance.mods.is_empty()
            || matches!(updates.state, ModCheckState::Checking(_))
            || (!force && !matches!(updates.state, ModCheckState::Idle))
        {
            return;
        }

        let Some(mut checker) =
            modrinth::ModUpdateChecker::new(&directory, instance.version.clone(), instance.loader)
        else {
            return;
        };

        let revision = updates.revision;
        let files: Vec<_> = instance
            .mods
            .iter()
            .map(|item| {
                let filename = &item.record.filename;

                (
                    filename.clone(),
                    updates.fingerprints.get(filename).cloned(),
                )
            })
            .collect();

        updates.results.clear();
        updates.state = ModCheckState::Checking(files[0].0.clone());
        self.prune_mod_selection(cx);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let mut remaining = files.into_iter().peekable();
            while remaining.peek().is_some() {
                let batch: Vec<_> = remaining.by_ref().take(64).collect();
                let (returned_checker, checked_batch) = cx
                    .background_executor()
                    .spawn(async move {
                        let results = checker.check_batch(&batch);
                        (checker, results)
                    })
                    .await;
                checker = returned_checker;
                let next_name = remaining.peek().map(|(name, _)| name.clone());
                let active = view.update(cx, |view, cx| {
                    let Some(instance) = view.library.instance_mut(id) else {
                        return false;
                    };

                    let updates = &mut instance.mod_updates;

                    if updates.revision != revision {
                        return false;
                    }

                    for (filename, fingerprint, checked) in checked_batch {
                        if let Some(fingerprint) = fingerprint {
                            updates.fingerprints.insert(filename.clone(), fingerprint);
                        } else {
                            updates.fingerprints.remove(&filename);
                        }

                        updates.results.insert(
                            filename,
                            match checked {
                                Ok(Some(result)) => ModCheckResult::Identified(result),
                                Ok(None) => ModCheckResult::Unidentified,
                                Err(error) => ModCheckResult::Failed(format!("{error:#}")),
                            },
                        );
                    }

                    updates.state = match next_name {
                        Some(next) => ModCheckState::Checking(next),
                        None => {
                            updates
                                .fingerprints
                                .retain(|filename, _| updates.results.contains_key(filename));
                            ModCheckState::Complete
                        }
                    };
                    cx.notify();
                    true
                });

                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn show_available_updates(&mut self, cx: &mut Context<Self>) {
        self.detail.mods.filter = ModFilter::Updates;
        cx.notify();
    }

    pub(crate) fn prune_mod_selection(&mut self, cx: &App) {
        let Route::Detail(id) = self.route else {
            return;
        };

        if let Some(instance) = self.library.instance(id) {
            let visible: HashSet<_> = self
                .detail
                .mods
                .visible(instance, cx)
                .into_iter()
                .map(|item| item.id)
                .collect();
            self.detail.mods.selected.retain(|id| visible.contains(id));
        }
    }

    pub(super) fn clear_mod_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let state = &mut self.detail.mods;
        if state.selected.is_empty() && !state.picking {
            return false;
        }

        state.selected.clear();
        state.picking = false;
        cx.notify();
        true
    }

    pub(super) fn close_mod_audit(&mut self) {
        self.detail.mods.audit = None;
        self.detail.mods.repair = None;
    }

    pub(super) fn dismiss_mod_audit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.detail.mods.audit.is_none() {
            return false;
        }

        self.close_mod_audit();
        self.move_detail_page(-SPACE_S3, window, cx);
        reset_scroll(&self.detail.scroll);
        cx.notify();
        true
    }

    pub(in crate::desktop) fn open_mod_audit(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_detail_tab(super::DetailTab::Mods, window, cx);
        self.move_detail_page(SPACE_S3, window, cx);
        self.audit_mods(id, cx);
    }

    fn audit_mods(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(dir) = instance.content_directory().map(|d| d.join("game/mods")) else {
            return;
        };

        let (loader, version, build) = (
            instance.loader,
            instance.version.clone(),
            instance.build.clone(),
        );
        let scan = cx.background_executor().spawn(async move {
            diagnostics::audit(&dir, loader, &version, build.as_deref()).map_err(|e| e.to_string())
        });
        let task = cx.spawn(async move |view, cx| {
            let report = scan.await;
            let _ = view.update(cx, |view, cx| {
                if view.detail.instance == Some(id)
                    && matches!(view.detail.mods.audit, Some(AuditPage::Scanning(_)))
                {
                    view.detail.mods.audit = Some(AuditPage::Ready(report));
                    cx.notify();
                }
            });
        });

        self.detail.mods.audit = Some(AuditPage::Scanning(task));
        reset_scroll(&self.detail.scroll);
        cx.notify();
    }

    fn mod_audit_page(
        &self,
        mut page: PageScaffold,
        id: ItemId,
        audit: &AuditPage,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let checking = self.detail.mods.repair.is_some();
        let applying = self
            .library
            .instance(id)
            .and_then(Instance::content_directory)
            .is_some_and(|path| self.repairing.contains(path));
        let desktop = !cfg!(target_os = "android");
        let stage = !desktop && self.appearance.staged;
        let busy = checking || self.instance_busy(id);
        let title = tr!("模组依赖检查");
        let parent = tr!("模组管理");
        let back = if stage {
            Button::icon_only("back-to-mods", parent, IconName::ArrowLeft)
                .variant(ButtonVariant::Ghost)
        } else {
            Button::back("back-to-mods", parent)
        }
        .on_click(cx.listener(|view, _, window, cx| {
            view.dismiss_mod_audit(window, cx);
        }));
        let disabled = matches!(audit, AuditPage::Scanning(_)) || busy;
        let retry = if stage {
            Button::icon_only(
                "rescan-mod-dependencies",
                tr!("重新检查"),
                IconName::RefreshCw,
            )
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(disabled))
        } else if desktop {
            panel::check_button(
                "rescan-mod-dependencies",
                tr!("重新检查"),
                IconName::RefreshCw,
                disabled,
                cx,
            )
        } else {
            Button::new("rescan-mod-dependencies", tr!("重新检查"))
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(disabled))
        };
        let retry = retry.on_click(cx.listener(move |view, _, _, cx| view.audit_mods(id, cx)));
        let mut summary = match audit {
            AuditPage::Ready(Ok(report)) => Some((
                tr_format!(
                    "已检查 {} 个文件 - {} 条提示",
                    report.checked,
                    report.findings.len()
                ),
                if report.findings.is_empty() {
                    StatusTone::Success
                } else {
                    StatusTone::Warning
                },
            )),
            _ => None,
        };
        let header = if stage {
            page = page.headerless();
            let note = summary.take().map(|(text, _)| text);
            Self::installed_heading(back, title, note, cx)
        } else {
            page.subpage(title, back);
            row().justify_end()
        };
        let mut summary = summary.map(|(text, tone)| status(text, tone, cx));
        let header = header
            .when(desktop, |row| {
                row.child(div().flex_1().min_w_0().children(summary.take()))
            })
            .child(retry);
        let panel = if desktop || stage {
            column()
                .w_full()
                .gap(if stage { SPACE_S2 } else { SPACE_S3 })
        } else {
            self.workspace_panel(cx)
        };

        let body =
            match audit {
                AuditPage::Scanning(_task) => panel.child(crate::design_system::loading_indicator(
                    "local-mod-audit",
                    tr!("正在检查已启用的模组"),
                    cx,
                )),
                AuditPage::Ready(Err(e)) => panel.child(status(e.clone(), StatusTone::Danger, cx)),
                AuditPage::Ready(Ok(audit)) => {
                    let colors = palette(cx);

                    let panel = panel
                        .children(summary)
                        .child(TEXT_CAPTION.apply(muted(
                            tr!("仅核对已启用的 JAR 声明。请按加载器日志确认，检查不会修改文件。"),
                            cx,
                        )))
                        .when(checking || applying, |panel| {
                            panel.child(crate::design_system::loading_indicator(
                                "mod-repair",
                                if applying {
                                    tr!("正在应用修复")
                                } else {
                                    tr!("正在下载并核验候选文件")
                                },
                                cx,
                            ))
                        })
                        .when(
                            !checking
                                && !applying
                                && audit.findings.iter().any(|item| item.repair.is_some()),
                            |panel| {
                                panel.child(TEXT_CAPTION.apply(muted(
                                    tr!("查找修复会从 Modrinth 下载候选文件，确认后才会修改实例。"),
                                    cx,
                                )))
                            },
                        );

                    if desktop || stage {
                        let body = panel.child(self.mod_findings(id, audit, busy, cx));
                        return page.body_header(Some(header)).body(body);
                    }

                    panel.children(audit.findings.iter().enumerate().map(|(index, finding)| {
                        let tone = match finding.problem {
                            Problem::Unknown | Problem::ServerOnly | Problem::Unverified => {
                                StatusTone::Warning
                            }
                            _ => StatusTone::Danger,
                        };

                        column()
                            .gap(SPACE_S1)
                            .pt(SPACE_S2)
                            .border_t(STROKE_DIVIDER)
                            .border_color(colors.border)
                            .child(
                                row()
                                    .flex_wrap()
                                    .child(status(finding.problem.label(), tone, cx))
                                    .child(TEXT_LABEL.apply(
                                        div().flex_1().min_w_0().child(finding.file.clone()),
                                    ))
                                    .when_some(finding.repair.clone(), |line, target| {
                                        line.child(
                                            Button::new(
                                                ("find-mod-repair", index as u32),
                                                tr!("查找修复"),
                                            )
                                            .tile()
                                            .variant(ButtonVariant::Outline)
                                            .state(ButtonState::disabled_if(busy))
                                            .on_click(
                                                cx.listener(move |view, _, window, cx| {
                                                    view.find_repair(
                                                        id,
                                                        index,
                                                        target.clone(),
                                                        window,
                                                        cx,
                                                    )
                                                }),
                                            ),
                                        )
                                    }),
                            )
                            .when(!finding.detail.is_empty(), |line| {
                                line.child(TEXT_CAPTION.apply(muted(finding.detail.clone(), cx)))
                            })
                    }))
                }
            };

        page.body_header(Some(header)).body(body)
    }

    pub(in crate::desktop) fn cancel_mod_source_lookup(&mut self) {
        self.detail.mods.source_lookup = None;
    }

    pub(super) fn open_mod_project(&mut self, id: ItemId, mod_id: ItemId, cx: &mut Context<Self>) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(item) = instance.mods.iter().find(|item| item.id == mod_id) else {
            return;
        };

        let updates = &instance.mod_updates;

        if let Some(url) = item.record.project_url(
            updates
                .identified(item)
                .map(|check| check.current.project_id.as_str()),
        ) {
            self.cancel_mod_source_lookup();
            cx.notify();
            cx.open_url(&url);
            return;
        }

        if self
            .detail
            .mods
            .source_lookup
            .as_ref()
            .is_some_and(|(pending, _)| *pending == mod_id)
        {
            return;
        }

        let mods = instance
            .content_directory()
            .filter(|_| {
                !matches!(
                    updates.results.get(&item.record.filename),
                    Some(ModCheckResult::Unidentified)
                )
            })
            .map(|directory| directory.join("game/mods"));

        let Some(mods) = mods else {
            self.cancel_mod_source_lookup();
            self.notify_warning(tr!("未找到此模组对应的项目页。"), cx);
            return;
        };

        let record = item.record.clone();
        let fingerprint = updates.fingerprints.get(&record.filename).cloned();
        let task = cx.spawn(async move |view, cx| {
            let filename = record.filename.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    modrinth::identify_mod_file(&mods, &filename, fingerprint.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.cancel_mod_source_lookup();
                cx.notify();

                if view.route != Route::Detail(id)
                    || view.detail.tab != super::DetailTab::Mods
                    || !view.library.instance(id).is_some_and(|instance| {
                        instance
                            .mods
                            .iter()
                            .any(|item| item.id == mod_id && item.record == record)
                    })
                {
                    return;
                }

                match result {
                    Ok(Some(version)) => {
                        if let Some(url) = record.project_url(Some(&version.project_id)) {
                            cx.open_url(&url);
                        }
                    }
                    Ok(None) => view.notify_warning(tr!("未找到此模组对应的项目页。"), cx),
                    Err(error) => view.notify_error(tr_format!("无法识别模组来源：{}", error), cx),
                }
            });
        });

        self.detail.mods.source_lookup = Some((mod_id, task));
        cx.notify();
    }

    fn set_mods_enabled(
        &mut self,
        id: ItemId,
        ids: &[ItemId],
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance_mut(id) else {
            return;
        };

        let Some(directory) = instance.content_directory().map(std::path::Path::to_owned) else {
            return;
        };

        let mut error = None;

        for item in instance
            .mods
            .iter_mut()
            .filter(|item| ids.contains(&item.id))
        {
            match store::set_mod_enabled(&directory, &item.record, enabled) {
                Ok(()) => item.enabled = enabled,
                Err(issue) => {
                    error.get_or_insert(issue);
                }
            }
        }

        self.library.sync_shared_content(id);
        self.prune_mod_selection(cx);

        if let Some(error) = error {
            self.notify_error(tr_format!("更改模组状态失败：{error:#}", error = error), cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn apply_mod_action(
        &mut self,
        id: ItemId,
        request: ModRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        // Opening or cancelling an update confirmation must leave the list as it was.
        let state = &self.detail.mods;
        let (kind, mut items) = match request {
            ModRequest::One(kind, target) => {
                let Some(item) = instance.mods.iter().find(|item| item.id == target) else {
                    return;
                };
                (kind, vec![item])
            }
            ModRequest::Selection(kind) => {
                let mut items = state.visible(instance, cx);
                items.retain(|item| state.selected.contains(&item.id));
                (kind, items)
            }
            ModRequest::VisibleUpdates => (ModAction::Update, state.visible(instance, cx)),
        };
        items.retain(|item| kind.applies(item, &instance.mod_updates));

        if items.is_empty() {
            return;
        }

        match kind {
            ModAction::Enable | ModAction::Disable => {
                let ids: Vec<_> = items.iter().map(|item| item.id).collect();
                self.set_mods_enabled(id, &ids, matches!(kind, ModAction::Enable), cx);
            }
            ModAction::Remove => {
                let (description, lines) = if let [item] = items.as_slice() {
                    let owner = tr_format!("实例「{}」", instance.name);

                    (
                        tr_format!("从{target}移除「{}」？", item.record.name, target = owner),
                        Vec::new(),
                    )
                } else {
                    (
                        tr_format!("从「{}」移除所选模组？", instance.name),
                        items.iter().map(|item| item.record.name.clone()).collect(),
                    )
                };

                let lines = if cfg!(target_os = "android") {
                    lines
                } else {
                    items
                        .iter()
                        .map(|item| {
                            let name = panel::display_name(item);
                            let file = &item.record.filename;
                            let suffix = if item.enabled { "" } else { ".disabled" };
                            format!("{name}\n{file}{suffix}")
                        })
                        .collect()
                };
                let description = shared_warning(instance, description);
                let ids: HashSet<_> = items.iter().map(|item| item.id).collect();
                self.confirm(
                    tr!("移除模组"),
                    description,
                    lines,
                    tr!("移除模组"),
                    ButtonVariant::Danger,
                    window,
                    cx,
                    move |view, _, cx| {
                        if view.instance_busy(id) {
                            return;
                        }

                        let Some(instance) = view.library.instance_mut(id) else {
                            return;
                        };

                        let Some(directory) =
                            instance.content_directory().map(std::path::Path::to_owned)
                        else {
                            return;
                        };

                        let mut error = None;
                        let before = instance.mods.len();

                        instance.mods.retain(|item| {
                            if !ids.contains(&item.id) {
                                return true;
                            }

                            match store::remove_mod(&directory, &item.record) {
                                Ok(()) => false,
                                Err(issue) => {
                                    error.get_or_insert(issue);
                                    true
                                }
                            }
                        });

                        if instance.mods.len() != before {
                            instance.mod_updates.invalidate();
                            view.check_mod_updates(id, false, cx);
                        }

                        view.library.sync_shared_content(id);
                        view.prune_mod_selection(cx);

                        if let Some(error) = error {
                            view.notify_error(
                                tr_format!("移除模组失败：{error:#}", error = error),
                                cx,
                            );
                        } else {
                            view.notify_success(
                                if matches!(request, ModRequest::One(..)) {
                                    tr!("已移除内容")
                                } else {
                                    tr!("已移除所选模组")
                                },
                                cx,
                            );
                        }
                    },
                );
            }
            ModAction::Update => {
                let Some(directory) = instance.content_directory().map(std::path::Path::to_owned)
                else {
                    return;
                };

                let ids: HashSet<_> = items.iter().map(|item| item.id).collect();
                let lines = items
                    .iter()
                    .filter_map(|item| {
                        let checked = instance.mod_updates.identified(item)?;
                        let target = checked.available.as_ref()?;

                        let state = if item.enabled {
                            tr!("已启用")
                        } else {
                            tr!("已停用")
                        };

                        if !cfg!(target_os = "android") {
                            return Some(format!(
                                "{} · {state}\n{} → {}\n{}",
                                panel::display_name(item),
                                checked.current.version_number,
                                target.version_number,
                                item.record.filename
                            ));
                        }

                        Some(format!(
                            "{} - {} → {} - {state}",
                            item.record.name, checked.current.version_number, target.version_number
                        ))
                    })
                    .collect();
                let request = modrinth::ModUpdateRequest {
                    directory,
                    game: instance.version.clone(),
                    loader: instance.loader,
                    inputs: instance
                        .mods
                        .iter()
                        .map(|item| modrinth::ModUpdateInput {
                            installed: modrinth::InstalledMod {
                                record: item.record.clone(),
                                enabled: item.enabled,
                            },
                            checked: instance.mod_updates.identified(item).cloned(),
                            selected: ids.contains(&item.id),
                        })
                        .collect(),
                };
                let origin = self.detail.origin;

                let (title, description, action, variant) = if instance.pack.is_some() {
                    (
                        tr!("更新整合包模组"),
                        tr!("单独更新模组可能破坏整合包的兼容性，造成依赖冲突、崩溃或存档加载异常。请核对以下版本。")
                            .to_owned(),
                        tr!("仍要更新"),
                        ButtonVariant::Warning,
                    )
                } else {
                    (
                        if ids.len() == 1 {
                            tr!("更新模组")
                        } else {
                            tr!("批量更新模组")
                        },
                        tr_format!("更新「{}」中的 {} 个模组？", instance.name, ids.len()),
                        tr!("开始更新"),
                        ButtonVariant::Primary,
                    )
                };

                self.confirm(
                    title,
                    shared_warning(instance, description),
                    lines,
                    action,
                    variant,
                    window,
                    cx,
                    move |view, window, cx| view.update_mods(id, request, origin, window, cx),
                );
            }
        }
    }
}
