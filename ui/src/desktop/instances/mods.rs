mod panel;
mod repair;

use std::collections::HashSet;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, ControlSize, IconName, InputState, StatusTone,
        checkbox, palette, search_field_on, status, toggle, tokens::*,
    },
    minecraft::{
        diagnostics::{self, Audit, Problem},
        modrinth,
    },
};

use crate::desktop::{
    app_shell::{AppShell, Route},
    assets::installed_mod_mark,
    catalog::ResourceKind,
    model::{InstalledMod, Instance, ItemId, ModCheckResult, ModCheckState, ModUpdates},
    page_scaffold::{PageActivity, PageScaffold},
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
        (Self::Updates, "有更新"),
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
    repair: Option<Task<()>>,
    source_lookup: Option<(ItemId, Task<()>)>,
}

impl ModPage {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let query = input("按模组名称搜索", window, cx, |view, cx| {
            view.prune_mod_selection(cx);
            reset_scroll(&view.detail.scroll);
            view.detail
                .mods
                .list_scroll
                .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        });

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
                self.filter
                    .includes(item, instance.mod_updates.available(item).is_some())
                    && (query.is_empty() || item.record.name.to_lowercase().contains(&query))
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

fn mod_columns(name: impl IntoElement, current: impl IntoElement, update: impl IntoElement) -> Div {
    row()
        .w_full()
        .child(
            div()
                .min_w(MODS_NAME_MIN_WIDTH)
                .flex_1()
                .flex_grow(1.3)
                .child(name),
        )
        .child(div().min_w_0().flex_1().child(current))
        .child(div().min_w_0().flex_1().flex_grow(1.2).child(update))
}

fn status_column(content: impl IntoElement) -> Div {
    div()
        .w(MODS_STATE_COLUMN_WIDTH)
        .flex_shrink_0()
        .child(content)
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

    pub(super) fn dismiss_mod_audit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.detail.mods.audit.is_none() {
            return false;
        }

        self.close_mod_audit();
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
        let busy = checking || self.instance_busy(id);
        page.subpage(
            tr!("模组依赖检查"),
            Button::back("back-to-mods", tr!("模组管理")).on_click(cx.listener(
                |view, _, _, cx| {
                    view.dismiss_mod_audit(cx);
                },
            )),
        );
        let header = row().justify_end().child(
            Button::new("rescan-mod-dependencies", tr!("重新检查"))
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(
                    matches!(audit, AuditPage::Scanning(_)) || busy,
                ))
                .on_click(cx.listener(move |view, _, _, cx| view.audit_mods(id, cx))),
        );
        let panel = self.workspace_panel(cx);

        let body = match audit {
            AuditPage::Scanning(_task) => panel.child(crate::design_system::loading_indicator(
                "local-mod-audit",
                tr!("正在检查已启用的模组"),
                cx,
            )),
            AuditPage::Ready(Err(e)) => panel.child(status(e.clone(), StatusTone::Danger, cx)),
            AuditPage::Ready(Ok(audit)) => {
                let colors = palette(cx);

                panel
                    .child(status(
                        tr_format!(
                            "已检查 {} 个文件 - {} 条提示",
                            audit.checked,
                            audit.findings.len()
                        ),
                        if audit.findings.is_empty() {
                            StatusTone::Success
                        } else {
                            StatusTone::Warning
                        },
                        cx,
                    ))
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
                    )
                    .children(audit.findings.iter().enumerate().map(|(index, finding)| {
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
                                                    view.find_repair(id, target.clone(), window, cx)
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

    pub(super) fn mods_page(
        &self,
        mut page: PageScaffold,
        instance: &Instance,
        short: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let field_surface = self.appearance.workspace_surface(cx);
        let state = &self.detail.mods;
        let colors = palette(cx);
        let id = instance.id;

        if let Some(audit) = &state.audit {
            return self.mod_audit_page(page, id, audit, cx);
        }

        let install = self.instance_install_state(id);
        let busy = self.instance_busy(id);
        let updates = &instance.mod_updates;
        let checking = matches!(updates.state, ModCheckState::Checking(_));
        let checked = matches!(updates.state, ModCheckState::Complete);
        let failed = updates
            .results
            .values()
            .filter(|result| matches!(result, ModCheckResult::Failed(_)))
            .count();
        let can_check = !busy
            && !checking
            && !instance.mods.is_empty()
            && instance.directory.is_some()
            && modrinth::loader_code(instance.loader).is_some();
        let visible = state.visible(instance, cx);
        let mark_ids: Vec<_> = visible.iter().map(|item| item.id).collect();
        let chosen: Vec<_> = visible
            .iter()
            .copied()
            .filter(|item| state.selected.contains(&item.id))
            .collect();
        let all_selected = !chosen.is_empty() && chosen.len() == visible.len();

        if let Some((mod_id, _)) = &state.source_lookup {
            page.add_activity(PageActivity::new(
                ("mod-source-loading", *mod_id),
                tr!("正在识别模组来源…"),
            ));
        }

        if checking {
            let done = updates.results.len();
            let total = instance.mods.len();
            page.add_activity(
                PageActivity::new(
                    ("mod-check-loading", id),
                    tr_format!("正在检查模组更新 - {}/{}", done, total),
                )
                .with_progress(tr!("检查更新"), done, total),
            );
        }

        let feedback = (install.is_some() || checked || failed != 0).then(|| {
            row()
                .min_w_0()
                .gap(SPACE_S2)
                .children(install.map(|(stage, tone)| status(stage, tone, cx)))
                .children(checked.then(|| {
                    let available = instance.available_mod_updates();
                    let missing = updates
                        .results
                        .values()
                        .filter(|result| matches!(result, ModCheckResult::Unidentified))
                        .count();
                    let identified = updates.results.len() - missing - failed;

                    let unidentified = if missing == 0 {
                        String::new()
                    } else {
                        tr_format!(" - {missing} 个未识别", missing = missing)
                    };

                    let summary = tr_format!(
                        "已识别 {identified} 个 - {available} 个可更新{unidentified}",
                        identified = identified,
                        available = available,
                        unidentified = unidentified
                    );

                    let tone = if available == 0 {
                        StatusTone::Neutral
                    } else {
                        StatusTone::Active
                    };

                    status(summary.clone(), tone, cx)
                        .id("mod-check-summary")
                        .min_w_0()
                        .truncate()
                        .tooltip(move |window, cx| Tooltip::new(summary.clone()).build(window, cx))
                }))
                .children((failed != 0).then(|| {
                    status(
                        tr_format!("{} 个模组检查失败", failed),
                        StatusTone::Warning,
                        cx,
                    )
                }))
        });

        let header = (!visible.is_empty()).then(|| {
            let header = row()
                .min_h(BUTTON_MEDIUM)
                .when(!chosen.is_empty(), |row| {
                    row.rounded(RADIUS_CONTROL)
                        .bg(colors.surface_selected.opacity(field_surface.a))
                })
                .px(SPACE_S3)
                .border_b(STROKE_DIVIDER)
                .border_color(self.appearance.workspace_divider(cx))
                .child(checkbox(
                    "select-visible-mods",
                    tr!("全选当前结果"),
                    all_selected,
                    !chosen.is_empty() && !all_selected,
                    busy,
                    cx.listener(move |view, select: &bool, _, cx| {
                        if *select {
                            view.detail.mods.selected.extend(&mark_ids);
                        } else {
                            view.detail.mods.selected.clear();
                        }

                        cx.notify();
                    }),
                ));

            if chosen.is_empty() {
                TEXT_LABEL.apply(
                    header
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(STROKE_CONTROL)
                                .child(mod_columns(
                                    tr!("模组名称"),
                                    tr!("当前版本"),
                                    tr!("可用更新"),
                                )),
                        )
                        .child(status_column(div().text_right().child(tr!("状态"))))
                        .text_color(colors.text_muted),
                )
            } else {
                header.child(
                    row()
                        .flex_1()
                        .justify_between()
                        .child(
                            TEXT_LABEL.apply(div().child(tr_format!("已选 {} 项", chosen.len()))),
                        )
                        .child(row().gap(SPACE_S2).children(ModAction::ALL.into_iter().map(
                            |(action, key, single, multiple)| {
                                let label = if chosen.len() == 1 {
                                    tr!(single)
                                } else {
                                    tr!(multiple)
                                };

                                Button::new(key, label)
                                    .tile()
                                    .size(ControlSize::Small)
                                    .variant(ButtonVariant::Ghost)
                                    .state(ButtonState::disabled_if(
                                        busy || !chosen
                                            .iter()
                                            .any(|item| action.applies(item, updates)),
                                    ))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.apply_mod_action(id, action, None, window, cx)
                                    }))
                            },
                        ))),
                )
            }
        });
        let actions =
            row()
                .child(div().flex_1().min_w_0().child(search_field_on(
                    "mod-search",
                    tr!("搜索模组"),
                    !short,
                    &state.query,
                    field_surface,
                    cx,
                )))
                .child(
                    Button::icon_only("check-mod-updates", tr!("检查更新"), IconName::RefreshCw)
                        .tile()
                        .variant(ButtonVariant::Ghost)
                        .state(ButtonState::disabled_if(!can_check))
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.check_mod_updates(id, true, cx)),
                        ),
                )
                .child(
                    Button::new("check-mod-dependencies", tr!("检查依赖"))
                        .tile()
                        .variant(ButtonVariant::Ghost)
                        .state(ButtonState::disabled_if(
                            busy || instance.directory.is_none(),
                        ))
                        .on_click(cx.listener(move |view, _, _, cx| view.audit_mods(id, cx))),
                )
                .child(
                    Button::new("import-local-mod", tr!("导入本地模组"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(
                            busy || instance.directory.is_none(),
                        ))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.pick_local_mods(id, window, cx)
                        })),
                )
                .child(
                    Button::labeled_icon("add-mod", tr!("添加模组"), IconName::Plus)
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .track_focus(&state.browse_focus)
                        .state(ButtonState::disabled_if(busy))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.browse_resources(ResourceKind::Mod, Some(id), window, cx)
                        })),
                );
        let labels = ModFilter::ALL.map(|(_, label)| tr!(label));
        let filters = crate::design_system::tabs(
            "mod-filters",
            &labels,
            ModFilter::ALL
                .iter()
                .position(|(filter, _)| *filter == state.filter)
                .unwrap_or_default(),
            field_surface.a,
            cx.listener(move |view, index: &usize, _, cx| {
                let filter = ModFilter::ALL[*index].0;
                if view.detail.mods.filter == filter {
                    return;
                }

                view.detail.mods.filter = filter;

                if filter == ModFilter::Updates {
                    view.check_mod_updates(id, false, cx);
                }

                view.prune_mod_selection(cx);
                reset_scroll(&view.detail.scroll);
                cx.notify();
            }),
            cx,
        );
        let toolbar = super::management_toolbar(
            actions,
            filters,
            self.appearance.workspace_divider(cx),
            feedback,
            tr_format!("共 {} 个模组", visible.len()),
            short,
            cx,
        )
        .children(header.map(|header| {
            column()
                .gap_0()
                .when(!self.appearance.has_backdrop(), |h| {
                    h.border_t(STROKE_DIVIDER).border_color(colors.text)
                })
                .child(header)
        }));

        let empty_state = (visible.is_empty() && !(checking && state.filter == ModFilter::Updates))
            .then(|| {
                self.detail_empty(
                    IconName::Puzzle,
                    if instance.mods.is_empty() {
                        tr!("此实例尚未安装模组。")
                    } else if state.filter == ModFilter::Updates
                        && checked
                        && state.query.read(cx).value().trim().is_empty()
                    {
                        if failed == 0 {
                            tr!("已识别的模组暂无可用更新。")
                        } else {
                            tr!("已检查成功的模组暂无更新。")
                        }
                    } else {
                        tr!("没有符合筛选条件的模组。")
                    },
                    cx,
                )
            });
        let mods_dir = instance
            .content_directory()
            .map(|dir| dir.join("game/mods"));
        let list = (!visible.is_empty()).then(|| {
            div()
                .id("installed-mods")
                .role(Role::List)
                .aria_label(tr!("已安装模组"))
                .children(visible.into_iter().map(|item| {
                    let mod_id = item.id;
                    let result = updates.results.get(&item.record.filename);
                    let identified = updates.identified(item);
                    let available = updates.available(item);
                    let project_id = identified.map_or(item.record.project_id.as_str(), |info| {
                        info.current.project_id.as_str()
                    });
                    let active = matches!(&updates.state, ModCheckState::Checking(filename)
                            if *filename == item.record.filename);
                    let availability = match result {
                        Some(ModCheckResult::Identified(_)) => available.unwrap_or(tr!("暂无更新")),
                        Some(ModCheckResult::Unidentified) => tr!("未识别"),
                        Some(ModCheckResult::Failed(_)) => tr!("检查更新失败"),
                        None if active => tr!("正在检查更新…"),
                        None if checking => tr!("等待检查"),
                        None => "—",
                    };
                    let failure = match result {
                        Some(ModCheckResult::Failed(error)) => Some(error.clone()),
                        _ => None,
                    };
                    let selected = state.selected.contains(&mod_id);
                    let entry = row()
                        .min_h(MODS_ROW_MIN_HEIGHT)
                        .px(SPACE_S3)
                        .when(selected, |row| {
                            row.rounded(RADIUS_CONTROL)
                                .bg(colors.surface_selected.opacity(field_surface.a))
                        })
                        .border_b(STROKE_DIVIDER)
                        .border_color(self.appearance.workspace_divider(cx))
                        .child(checkbox(
                            ("select-mod", mod_id),
                            tr_format!("选择 {}", item.record.name),
                            selected,
                            false,
                            busy,
                            cx.listener(move |view, select: &bool, _, cx| {
                                if *select {
                                    view.detail.mods.selected.insert(mod_id);
                                } else {
                                    view.detail.mods.selected.remove(&mod_id);
                                }

                                cx.notify();
                            }),
                        ));
                    let enabled = row()
                        .gap(SPACE_S2)
                        .justify_end()
                        .child(toggle(
                            ("toggle-mod", mod_id),
                            tr_format!("启用 {}", item.record.name),
                            item.enabled,
                            busy,
                            cx.listener(move |view, enabled: &bool, _, cx| {
                                view.set_mods_enabled(id, &[mod_id], *enabled, cx);
                            }),
                        ))
                        .child(TEXT_LABEL.apply(muted(
                            if item.enabled {
                                tr!("已启用")
                            } else {
                                tr!("已停用")
                            },
                            cx,
                        )));
                    let columns = mod_columns(
                        row()
                            .gap(SPACE_S2)
                            .min_w_0()
                            .child(installed_mod_mark(
                                mods_dir.as_deref(),
                                item,
                                project_id,
                                SPACE_S8,
                                cx,
                            ))
                            .child(
                                TEXT_BODY
                                    .apply(div().min_w_0().child(item.record.name.clone()))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                        TEXT_CAPTION.apply(
                            muted(
                                identified.map_or_else(
                                    || match item.record.version.as_str() {
                                        "" => tr!("本地文件").into(),
                                        "整合包随附" => tr!("整合包随附").into(),
                                        version => version.into(),
                                    },
                                    |result| result.current.version_number.clone(),
                                ),
                                cx,
                            )
                            .text_ellipsis()
                            .whitespace_nowrap(),
                        ),
                        TEXT_CAPTION.apply(
                            div()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .when(available.is_some(), |value| {
                                    value
                                        .text_color(colors.accent)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(available.is_none(), |value| {
                                    value.text_color(colors.text_muted)
                                })
                                .child(availability.to_owned()),
                        ),
                    );
                    let open = Button::with_content(
                        ("open-mod-project", mod_id),
                        tr_format!("打开 {} 的项目页", item.record.name),
                        columns.min_h(MODS_ROW_MIN_HEIGHT - STROKE_DIVIDER - STROKE_CONTROL * 2.),
                    )
                    .tile()
                    .full_width()
                    .padding(px(0.), px(0.))
                    .variant(ButtonVariant::Ghost)
                    .surface_opacity(field_surface.a)
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.open_mod_project(id, mod_id, cx)),
                    );
                    let line = entry
                        .child(div().flex_1().min_w_0().child(open))
                        .child(status_column(enabled))
                        .id(("installed-mod", mod_id))
                        .role(Role::ListItem)
                        .when_some(failure, |line, error| {
                            line.aria_description(error.clone()).when(
                                !cfg!(target_os = "android"),
                                |line| {
                                    line.tooltip(move |window, cx| {
                                        Tooltip::new(error.clone()).build(window, cx)
                                    })
                                },
                            )
                        });

                    super::management::Target::Mod(mod_id).wrap(id, &item.record.name, line, cx)
                }))
        });

        page.body_header(Some(toolbar))
            .body(div().children(empty_state).children(list))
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
        kind: ModAction,
        target: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let items: Vec<_> = if let Some(target) = target {
            instance
                .mods
                .iter()
                .filter(|item| item.id == target && kind.applies(item, &instance.mod_updates))
                .collect()
        } else {
            self.detail
                .mods
                .visible(instance, cx)
                .into_iter()
                .filter(|item| {
                    self.detail.mods.selected.contains(&item.id)
                        && kind.applies(item, &instance.mod_updates)
                })
                .collect()
        };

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
                                if target.is_some() {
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
                    description,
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
