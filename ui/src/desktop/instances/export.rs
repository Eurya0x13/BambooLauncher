use std::{path::PathBuf, sync::Arc};

#[cfg(not(target_os = "android"))]
use gpui_kit::PathPromptOptions;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Context, Entity, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window, div,
    uniform_list,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, SelectFieldState, StatusTone, labeled_checkbox,
        list_scrollbar, loading_indicator, palette, progress, select_field_on, status, tokens::*,
    },
    minecraft::modrinth::{ExportFileKind, ExportOptions, ExportPlan, ExportSource},
};

use super::super::{
    app_shell::{AppShell, Route},
    model::ItemId,
    page_scaffold::PageScaffold,
    widgets::{column, muted, row, select},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Scan,
    Review,
    #[cfg(not(target_os = "android"))]
    ChooseFolder,
    Write,
    Done,
}

struct ExportItem {
    name: String,
    detail: String,
    shared: bool,
    options: ExportOptions,
    plan: Option<Result<Arc<ExportPlan>, String>>,
    outcome: Option<Result<String, String>>,
}

pub(in crate::desktop) struct InstanceExport {
    id: ItemId,
    items: Vec<ExportItem>,
    phase: Phase,
    active: Entity<SelectFieldState<usize>>,
    scroll: UniformListScrollHandle,
    destination: Option<PathBuf>,
}

impl InstanceExport {
    pub(in crate::desktop) fn in_progress(&self) -> bool {
        match self.phase {
            Phase::Write => true,
            #[cfg(not(target_os = "android"))]
            Phase::ChooseFolder => true,
            _ => false,
        }
    }
}

impl AppShell {
    pub(in crate::desktop) fn review_instance_exports(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_export.is_some() {
            self.navigate(Route::ExportInstances, window, cx);
            return;
        }

        let sources: Vec<_> = self
            .library
            .instances
            .iter()
            .filter_map(|instance| {
                if !self.instance_list.selected.contains(&instance.id) {
                    return None;
                }

                Some(ExportSource {
                    name: instance.name.clone(),
                    game: instance.version.clone(),
                    loader: instance.loader,
                    build: instance.build.clone(),
                    directory: instance.directory.clone()?,
                    content: instance.content_directory()?.to_owned(),
                })
            })
            .collect();

        if sources.is_empty() {
            return;
        }

        let items: Vec<_> = sources
            .iter()
            .map(|source| {
                let loader = source.loader.label();
                let detail = source.build.as_ref().map_or_else(
                    || format!("Minecraft {} - {loader}", source.game),
                    |build| format!("Minecraft {} - {loader} {build}", source.game),
                );

                ExportItem {
                    name: source.name.clone(),
                    detail,
                    shared: source.directory != source.content,
                    options: ExportOptions::default(),
                    plan: None,
                    outcome: None,
                }
            })
            .collect();
        let choices = items
            .iter()
            .enumerate()
            .map(|(index, item)| Choice::new(index, format!("{} - {}", item.name, item.detail)))
            .collect();
        let active = select(choices, 0, window, cx, |view, _, cx| {
            if let Some(page) = &mut view.instance_export {
                page.scroll = UniformListScrollHandle::new();
            }

            cx.notify();
        });
        let id = self.library.allocate_id();

        self.instance_export = Some(InstanceExport {
            id,
            items,
            phase: Phase::Scan,
            active,
            scroll: UniformListScrollHandle::new(),
            destination: None,
        });
        self.navigate(Route::ExportInstances, window, cx);
        cx.spawn_in(window, async move |view, cx| {
            for (index, source) in sources.into_iter().enumerate() {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        ExportPlan::scan(source)
                            .map(Arc::new)
                            .map_err(|error| format!("{error:#}"))
                    })
                    .await;
                let active = view.update_in(cx, |view, _, cx| {
                    let Some(page) = view.instance_export.as_mut().filter(|page| page.id == id)
                    else {
                        return false;
                    };

                    page.items[index].plan = Some(result);

                    if index + 1 == page.items.len() {
                        page.phase = Phase::Review;
                    }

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

    pub(in crate::desktop) fn close_instance_export(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_back(Route::Instances, window, cx);

        if self.instance_list.multi_select {
            self.instance_list.export_focus.focus(window, cx);
        }
    }

    #[cfg(not(target_os = "android"))]
    fn choose_export_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self
            .instance_export
            .as_mut()
            .filter(|page| page.phase == Phase::Review)
        else {
            return;
        };

        page.phase = Phase::ChooseFolder;
        cx.notify();
        let id = page.id;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("选择整合包输出文件夹").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = selection.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(page) = view.instance_export.as_mut().filter(|page| page.id == id) else {
                    return;
                };

                page.phase = Phase::Review;

                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            view.write_instance_exports(Some(path), window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => view.notify_error(tr!("无法打开文件选择器"), cx),
                }

                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(target_os = "android")]
    fn choose_export_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write_instance_exports(None, window, cx);
    }

    fn write_instance_exports(
        &mut self,
        destination: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self
            .instance_export
            .as_mut()
            .filter(|page| page.phase == Phase::Review)
        else {
            return;
        };

        let jobs: Vec<_> = page
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let plan = item.plan.as_ref()?.as_ref().ok()?.clone();
                Some((index, plan, item.options))
            })
            .collect();

        if jobs.is_empty() {
            return;
        }

        let id = page.id;
        page.phase = Phase::Write;
        page.destination = destination.clone();
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let jobs_total = jobs.len();
            for (job, (index, plan, options)) in jobs.into_iter().enumerate() {
                let destination = destination.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        write_pack(&plan, options, destination)
                            .map_err(|error| format!("{error:#}"))
                    })
                    .await;
                let _ = view.update_in(cx, |view, _, cx| {
                    let Some(page) = view.instance_export.as_mut().filter(|page| page.id == id)
                    else {
                        return;
                    };

                    page.items[index].outcome = Some(result);

                    if job + 1 == jobs_total {
                        page.phase = Phase::Done;

                        if view.route != Route::ExportInstances {
                            let written = page
                                .items
                                .iter()
                                .filter(|item| matches!(item.outcome, Some(Ok(_))))
                                .count();

                            if written == page.items.len() {
                                view.notify_success(tr!("已导出整合包"), cx);
                            } else if written == 0 {
                                view.notify_error(tr!("整合包导出失败"), cx);
                            } else {
                                view.notify_warning(tr!("部分整合包未能导出"), cx);
                            }
                        }
                    }

                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(in crate::desktop) fn instance_export_page(&self, cx: &Context<Self>) -> PageScaffold {
        let mut scaffold =
            PageScaffold::new("instance-export", tr!("导出整合包"), DESKTOP_MAIN_PADDING);

        scaffold.place_back(
            Button::back("export-back", tr!("实例")).on_click(
                cx.listener(|view, _, window, cx| view.close_instance_export(window, cx)),
            ),
        );
        let Some(page) = &self.instance_export else {
            return scaffold;
        };

        let ready = page
            .items
            .iter()
            .filter(|item| matches!(item.plan, Some(Ok(_))))
            .count();
        let finished = page
            .items
            .iter()
            .filter(|item| item.outcome.is_some())
            .count();
        let exported = page
            .items
            .iter()
            .filter(|item| matches!(item.outcome, Some(Ok(_))))
            .count();
        let index = page.active.read(cx).selected_value().copied().unwrap_or(0);
        let item = &page.items[index];
        if page.phase == Phase::Review {
            scaffold = scaffold.footer(
                row().justify_end().child(
                    Button::new("export-confirm", tr!("导出 .mrpack"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .state(ButtonState::disabled_if(ready == 0))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.choose_export_destination(window, cx)
                        })),
                ),
            );
        }

        #[cfg(not(target_os = "android"))]
        if page.phase == Phase::Done
            && exported > 0
            && let Some(path) = &page.destination
        {
            let path = path.clone();
            scaffold = scaffold.footer(
                row().justify_end().child(
                    Button::new("export-open-folder", tr!("打开输出文件夹"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, _, cx| cx.open_with_system(&path)),
                ),
            );
        }

        if matches!(page.phase, Phase::Write | Phase::Done) {
            return export_results(
                scaffold,
                page,
                ready,
                finished,
                exported,
                self.appearance.workspace_surface(cx),
                cx,
            );
        }

        let mut toolbar =
            row()
                .flex_wrap()
                .items_end()
                .child(div().flex_1().min_w(SPACE_S12 * 4.).child(select_field_on(
                    "export-instance-picker",
                    tr!("核对实例"),
                    tr!("选择实例"),
                    &page.active,
                    self.appearance.workspace_surface(cx),
                    cx,
                )));

        if let Some(Ok(plan)) = &item.plan {
            let can_review = page.phase == Phase::Review;
            for (saves, label, checked, kind) in [
                (
                    true,
                    tr!("包含存档"),
                    item.options.saves,
                    ExportFileKind::Save,
                ),
                (
                    false,
                    tr!("包含本地内容"),
                    item.options.local,
                    ExportFileKind::Local,
                ),
            ] {
                let available = plan.files().iter().any(|file| file.kind() == kind);
                toolbar = toolbar.child(labeled_checkbox(
                    if saves {
                        "export-saves"
                    } else {
                        "export-local"
                    },
                    label,
                    checked,
                    !can_review || !available,
                    cx.listener(move |view, value, _, cx| {
                        if let Some(page) = view
                            .instance_export
                            .as_mut()
                            .filter(|page| page.phase == Phase::Review)
                        {
                            let options = &mut page.items[index].options;
                            if saves {
                                options.saves = *value;
                            } else {
                                options.local = *value;
                            }

                            cx.notify();
                        }
                    }),
                ));
            }
        }

        let mut notes = column()
            .gap(SPACE_S1)
            .child(TEXT_LABEL.apply(muted(
                tr!("Modrinth (.mrpack) - 每个实例单独生成一个文件"),
                cx,
            )))
            .child(TEXT_CAPTION.apply(muted(
                tr_format!(
                    "已核对 {ready} / {total} 个实例。每个实例的包含选项单独保存。",
                    ready = ready,
                    total = page.items.len()
                ),
                cx,
            )));
        #[cfg(target_os = "android")]
        {
            notes =
                notes.child(TEXT_CAPTION.apply(muted(tr!("输出位置 - 下载/BambooLauncher"), cx)));
        }

        if item.shared {
            notes = notes.child(
                TEXT_CAPTION.apply(muted(tr!("该实例使用共享游戏目录。请核对其中的文件。"), cx)),
            );
        }

        scaffold = scaffold.toolbar(toolbar).body(notes);

        let Some(result) = &item.plan else {
            return scaffold.body(loading_indicator(
                "export-scanning",
                tr!("正在核对实例文件…"),
                cx,
            ));
        };

        match result {
            Ok(plan) => export_preview(scaffold, page, plan, item.options, cx),
            Err(error) => scaffold
                .body(status(tr!("无法核对此实例"), StatusTone::Danger, cx))
                .body(TEXT_LABEL.apply(div().child(error.clone()))),
        }
    }
}

fn export_preview(
    mut scaffold: PageScaffold,
    page: &InstanceExport,
    plan: &Arc<ExportPlan>,
    options: ExportOptions,
    cx: &Context<AppShell>,
) -> PageScaffold {
    let colors = palette(cx);
    let total = plan.files().len();
    let included = plan
        .files()
        .iter()
        .filter(|file| file.included(options))
        .count();

    if plan.lookup_failed {
        scaffold = scaffold.body(TEXT_CAPTION.apply(muted(
            tr!("Modrinth 查询不完整。未确认的文件按本地内容处理。"),
            cx,
        )));
    }

    if plan.skipped_links > 0 {
        scaffold = scaffold.body(TEXT_CAPTION.apply(muted(
            tr_format!(
                "已跳过 {count} 个链接或特殊文件。",
                count = plan.skipped_links
            ),
            cx,
        )));
    }

    if total == 0 {
        return scaffold.body(TEXT_LABEL.apply(muted(tr!("此包只记录游戏和加载器版本。"), cx)));
    }

    scaffold = scaffold.body(TEXT_LABEL.apply(muted(
        tr_format!(
            "包含 {included} / {total} 个文件",
            included = included,
            total = total
        ),
        cx,
    )));
    let plan = Arc::clone(plan);
    let list = uniform_list("export-preview-rows", total, move |range, _, cx| {
        plan.files()[range]
            .iter()
            .map(|file| {
                let kind = match file.kind() {
                    ExportFileKind::Reference => tr!("下载引用"),
                    ExportFileKind::Local => tr!("本地内容"),
                    ExportFileKind::Save => tr!("存档"),
                };
                let include = file.included(options);

                let label = if include {
                    tr!("已包含")
                } else {
                    tr!("未包含")
                };

                TEXT_LABEL.apply(
                    row()
                        .w_full()
                        .min_w_0()
                        .h(BUTTON_MEDIUM)
                        .px(LIST_ACTION_PADDING)
                        .border_b(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .child({
                            let path = file.path.clone();

                            div()
                                .id(path.clone())
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(path.clone())
                                .tooltip(move |window, cx| {
                                    Tooltip::new(path.clone()).build(window, cx)
                                })
                        })
                        .child(
                            TEXT_CAPTION
                                .apply(muted(kind, cx))
                                .w(SPACE_S12 * 1.8)
                                .whitespace_nowrap(),
                        )
                        .child(
                            TEXT_CAPTION
                                .apply(muted(export_size(file.size), cx))
                                .w(SPACE_S12 * 1.7)
                                .whitespace_nowrap(),
                        )
                        .child(
                            status(
                                label,
                                if include {
                                    StatusTone::Success
                                } else {
                                    StatusTone::Neutral
                                },
                                cx,
                            )
                            .w(SPACE_S12 * 1.6),
                        ),
                )
            })
            .collect()
    })
    .w_full()
    .flex_1()
    .min_h_0();

    scaffold
        .fixed_body()
        .body(list_scrollbar(list, &page.scroll).flex_1().min_h_0())
}

fn export_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{:.1} MiB", bytes as f64 / 1_048_576.)
    }
}

fn export_results(
    mut scaffold: PageScaffold,
    page: &InstanceExport,
    ready: usize,
    finished: usize,
    exported: usize,
    surface: gpui_kit::Hsla,
    cx: &Context<AppShell>,
) -> PageScaffold {
    let colors = palette(cx);
    let total = page.items.len();
    let current = page
        .items
        .iter()
        .position(|item| matches!(item.plan, Some(Ok(_))) && item.outcome.is_none());
    let rows = page.items.iter().enumerate().map(|(index, item)| {
        let (label, tone, detail) = match (&item.plan, &item.outcome) {
            (Some(Err(error)), _) | (_, Some(Err(error))) => {
                (tr!("失败"), StatusTone::Danger, Some(error))
            }
            (_, Some(Ok(file))) => (tr!("已导出"), StatusTone::Success, Some(file)),
            _ if Some(index) == current => (tr!("正在导出"), StatusTone::Active, None),
            _ => (tr!("等待中"), StatusTone::Neutral, None),
        };

        column()
            .gap(SPACE_S1)
            .px(SPACE_S4)
            .py(SPACE_S3)
            .border_b(STROKE_DIVIDER)
            .border_color(colors.border)
            .child(
                row()
                    .justify_between()
                    .child(TEXT_LABEL.apply(div().child(item.name.clone())))
                    .child(status(label, tone, cx)),
            )
            .children(detail.map(|detail| TEXT_CAPTION.apply(muted(detail.clone(), cx))))
    });

    let summary = if page.phase == Phase::Done {
        tr_format!(
            "成功导出 {exported} / {total} 个整合包",
            exported = exported,
            total = total
        )
    } else {
        tr_format!(
            "已处理 {finished} / {ready} 个整合包",
            finished = finished,
            ready = ready
        )
    };

    scaffold = scaffold.body(
        TEXT_LABEL.apply(
            div()
                .id("export-result-count")
                .role(Role::Status)
                .child(summary),
        ),
    );

    if page.phase == Phase::Write {
        scaffold = scaffold.body(progress(
            "export-batch-progress",
            tr!("导出进度"),
            finished as f32 / ready as f32,
            cx,
        ));
    }

    scaffold.body(column().bg(surface).children(rows))
}

#[cfg(not(target_os = "android"))]
fn write_pack(
    plan: &ExportPlan,
    options: ExportOptions,
    destination: Option<PathBuf>,
) -> anyhow::Result<String> {
    let path = plan.write(&destination.expect("desktop output folder"), options)?;
    Ok(path.display().to_string())
}

#[cfg(target_os = "android")]
fn write_pack(
    plan: &ExportPlan,
    options: ExportOptions,
    _destination: Option<PathBuf>,
) -> anyhow::Result<String> {
    let temporary = tempfile::tempdir_in(crate::minecraft::data_dir()?)?;
    let path = plan.write(temporary.path(), options)?;
    bamboo_core::android::publish_pack_export(&path)
}
