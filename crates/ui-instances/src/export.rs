use bamboo_design::{
    design_system::{
        Button, ButtonState, ButtonVariant, SelectFieldState, StatusTone, labeled_checkbox,
        list_scrollbar, loading_indicator, palette, progress, select_field_on, status, tokens::*,
    },
    page_scaffold::PageScaffold,
};
use bamboo_minecraft::minecraft::modrinth::{ExportFileKind, ExportOptions, ExportPlan};
use bamboo_ui_model::model::ItemId;
use bamboo_ui_widgets::{Dispatch, column, muted, row};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    App, Entity, Hsla, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, div, uniform_list,
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Scan,
    Review,
    #[cfg(not(target_os = "android"))]
    ChooseFolder,
    Write,
    Done,
}

pub struct ExportItem {
    pub name: String,
    pub detail: String,
    pub shared: bool,
    pub options: ExportOptions,
    pub plan: Option<Result<Arc<ExportPlan>, String>>,
    pub outcome: Option<Result<String, String>>,
}

pub struct InstanceExport {
    pub id: ItemId,
    pub items: Vec<ExportItem>,
    pub phase: Phase,
    pub active: Entity<SelectFieldState<usize>>,
    pub scroll: UniformListScrollHandle,
    pub destination: Option<PathBuf>,
}

impl InstanceExport {
    pub fn in_progress(&self) -> bool {
        match self.phase {
            Phase::Write => true,
            #[cfg(not(target_os = "android"))]
            Phase::ChooseFolder => true,
            _ => false,
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Back,
    Choose,
    Include {
        index: usize,
        saves: bool,
        value: bool,
    },
}

pub fn render(
    page: Option<&InstanceExport>,
    surface: Hsla,
    actions: Dispatch<Action>,
    cx: &App,
) -> PageScaffold {
    let mut scaffold =
        PageScaffold::new("instance-export", tr!("导出整合包"), DESKTOP_MAIN_PADDING);

    scaffold
        .place_back(Button::back("export-back", tr!("实例")).on_click(actions.click(Action::Back)));
    let Some(page) = page else {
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
                    .on_click(actions.click(Action::Choose)),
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
        return export_results(scaffold, page, ready, finished, exported, surface, cx);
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
                surface,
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
                actions.change(move |value| Action::Include {
                    index,
                    saves,
                    value: *value,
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
        notes = notes.child(TEXT_CAPTION.apply(muted(tr!("输出位置 - 下载/BambooLauncher"), cx)));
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

fn export_preview(
    mut scaffold: PageScaffold,
    page: &InstanceExport,
    plan: &Arc<ExportPlan>,
    options: ExportOptions,
    cx: &App,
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
    cx: &App,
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
