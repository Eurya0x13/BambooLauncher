use std::{path::PathBuf, sync::Arc};

use super::super::{
    app_shell::{AppShell, Route},
    page_scaffold::PageScaffold,
    widgets::select,
};
use crate::{
    design_system::Choice,
    minecraft::modrinth::{ExportOptions, ExportPlan, ExportSource},
};
#[cfg(not(target_os = "android"))]
use gpui_kit::PathPromptOptions;
use gpui_kit::{Context, UniformListScrollHandle, Window};

pub(in crate::desktop) use bamboo_ui_instances::export::InstanceExport;
use bamboo_ui_instances::export::{self, Action, ExportItem, Phase};
use bamboo_ui_widgets::Dispatch;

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
        export::render(
            self.instance_export.as_ref(),
            self.appearance.workspace_surface(cx),
            Dispatch::new(cx, |view, action, window, cx| match action {
                Action::Back => view.close_instance_export(window, cx),
                Action::Choose => view.choose_export_destination(window, cx),
                Action::Include {
                    index,
                    saves,
                    value,
                } => {
                    if let Some(page) = view
                        .instance_export
                        .as_mut()
                        .filter(|page| page.phase == Phase::Review)
                    {
                        let options = &mut page.items[index].options;
                        if saves {
                            options.saves = value;
                        } else {
                            options.local = value;
                        }

                        cx.notify();
                    }
                }
            }),
            cx,
        )
    }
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
