use super::{AppShell, PageScaffold};
use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, StatusTone, disclosure_body,
        loading_indicator, palette, progress, status, tokens::*,
    },
    desktop::{
        app_shell::Route,
        instances::{DetailTab, storage::size},
        model::ItemId,
        widgets::{column, muted, row},
    },
    minecraft::storage::{self, Folder, Usage},
};
use gpui_kit::{
    App, ClipboardItem, Context, Div, FontWeight, ParentElement as _, Styled as _, div,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const PAGE: usize = 8;

use bamboo_ui_settings::directories::*;

impl AppShell {
    pub(super) fn scan_directories(
        &mut self,
        approved: Option<Arc<Cleanup>>,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.game_settings.directories;
        if state.working {
            return;
        }

        state.working = true;
        let cleaning = approved.is_some();
        let work = cx
            .background_executor()
            .spawn(async move { Summary::read(approved) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if cleaning {
                    if let Some(error) = result.errors.first() {
                        view.notify_error(error.clone(), cx);
                    } else {
                        view.notify_success(tr!("已清理所选缓存"), cx);
                    }
                }

                let state = &mut view.game_settings.directories;
                state.working = false;
                state.result = Some(result);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn directories_scan_actions(&self, cx: &Context<Self>) -> Div {
        let state = &self.game_settings.directories;
        let mut actions = row().gap(SPACE_S2);

        if state.working {
            actions = actions.child(loading_indicator(
                "directories-working",
                tr!("正在检查存储空间"),
                cx,
            ));
        }

        actions.child(
            Button::labeled_icon("directories-scan", tr!("重新扫描"), IconName::RefreshCw)
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(state.working))
                .on_click(cx.listener(|v, _, _, cx| v.scan_directories(None, cx))),
        )
    }

    pub(super) fn directories_stage_body(&self, cx: &Context<Self>) -> Div {
        let state = &self.game_settings.directories;
        let colors = palette(cx);
        let mut body = column().gap(SPACE_S4).w_full();

        let Some(summary) = &state.result else {
            return body.child(TEXT_DETAIL.apply(muted(tr!("正在检查存储空间…"), cx)));
        };

        for error in &summary.errors {
            body = body.child(status(error.clone(), StatusTone::Danger, cx));
        }

        for (location, r) in &summary.reports {
            let id = location.id();
            let mut overview = column().gap(SPACE_S2).child(
                row()
                    .justify_between()
                    .child(
                        TEXT_LABEL
                            .apply(div().child(tr_format!("启动器占用 {}", size(r.usage.bytes)))),
                    )
                    .child(TEXT_DETAIL.apply(muted(tr_format!("共 {} 个文件", r.usage.files), cx))),
            );

            if let Some(disk) = &r.capacity {
                let used = disk.total.saturating_sub(disk.available);
                overview =
                    overview
                        .child(progress(
                            id,
                            tr!("磁盘已用空间"),
                            used as f32 / disk.total as f32,
                            cx,
                        ))
                        .child(
                            row()
                                .justify_between()
                                .flex_wrap()
                                .child(TEXT_CAPTION.apply(muted(
                                    tr_format!("磁盘已用 {} / {}", size(used), size(disk.total)),
                                    cx,
                                )))
                                .child(TEXT_CAPTION.apply(muted(
                                    tr_format!("磁盘可用 {}", size(disk.available)),
                                    cx,
                                ))),
                        );
            }

            overview = overview.child(path_row(id, &r.root, r.exists, cx));

            if r.usage.skipped != 0 {
                overview = overview.child(status(
                    tr_format!(
                        "已跳过 {} 个链接、特殊文件或不可读取的条目。",
                        r.usage.skipped
                    ),
                    StatusTone::Warning,
                    cx,
                ));
            }

            body = body.child(overview);
        }

        for (location, r) in &summary.reports {
            let id = location.id();
            let mut group = column()
                .gap_0()
                .w_full()
                .pt(SPACE_S3)
                .border_t(STROKE_DIVIDER)
                .border_color(colors.border)
                .child(TEXT_LABEL.apply(muted(tr!("目录明细"), cx)).pb(SPACE_S2));
            let mut has_rows = false;

            for key in storage::CATEGORIES {
                let path = r.root.join(key);
                let entry = r.folders.iter().find(|f| f.path == path);

                if entry.is_none()
                    && (cfg!(target_os = "android")
                        || !matches!(key, "instances" | "minecraft" | "shared-game"))
                {
                    continue;
                }

                if has_rows {
                    group = group.child(div().h(STROKE_DIVIDER).bg(colors.border));
                }

                has_rows = true;
                group = group.child(self.directory_group(
                    format!("{id}-{key}"),
                    label(key),
                    path,
                    entry,
                    cx,
                ));
            }

            if r.other.files > 0 {
                group = group.child(
                    line(cx)
                        .border_t(if has_rows {
                            STROKE_DIVIDER
                        } else {
                            gpui_kit::px(0.)
                        })
                        .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
                        .pr(ui_length(SPACE_S2 + ICON_INLINE))
                        .child(TEXT_BODY.apply(div().child(tr!("其他启动器数据"))))
                        .child(amount(r.other, cx)),
                );
            }

            if has_rows || r.other.files > 0 {
                body = body.child(group);
            }
        }

        body = body.child(TEXT_CAPTION.apply(muted(
            tr!("按文件大小统计。共享目录只计一次，已用空间包含磁盘上的其他文件。"),
            cx,
        )));

        if summary.busy {
            body = body.child(status(
                tr!("尚有下载任务，已保留全部下载缓存和断点。"),
                StatusTone::Warning,
                cx,
            ));
        } else if let Some(plan) = &summary.cleanup {
            body = body.child(
                div()
                    .pt(SPACE_S3)
                    .border_t(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .child(self.cleanup_row(plan.clone(), cx)),
            );
        }

        body
    }

    pub(super) fn directories_page(&self, page: PageScaffold, cx: &Context<Self>) -> PageScaffold {
        let state = &self.game_settings.directories;
        let header = self.detail_section(IconName::HardDrive, tr!("存储概览"), cx);
        let actions = self.directories_scan_actions(cx);
        let mut storage = self.settings_panel(cx).child(header.child(actions));
        let mut body = column().gap(SPACE_S4);

        let Some(summary) = &state.result else {
            return page.body(storage);
        };

        for error in &summary.errors {
            storage = storage.child(status(error.clone(), StatusTone::Danger, cx));
        }

        for (location, r) in &summary.reports {
            let id = location.id();
            #[cfg(target_os = "android")]
            {
                storage = storage.child(TEXT_H3.apply(div().child(location.title())));
            }
            let mut overview = column().gap(SPACE_S2).child(
                row()
                    .justify_between()
                    .child(
                        TEXT_LABEL
                            .apply(div().child(tr_format!("启动器占用 {}", size(r.usage.bytes)))),
                    )
                    .child(TEXT_DETAIL.apply(muted(tr_format!("共 {} 个文件", r.usage.files), cx))),
            );

            if let Some(disk) = &r.capacity {
                let used = disk.total.saturating_sub(disk.available);
                overview =
                    overview
                        .child(progress(
                            id,
                            tr!("磁盘已用空间"),
                            used as f32 / disk.total as f32,
                            cx,
                        ))
                        .child(
                            row()
                                .justify_between()
                                .flex_wrap()
                                .child(TEXT_CAPTION.apply(muted(
                                    tr_format!("磁盘已用 {} / {}", size(used), size(disk.total)),
                                    cx,
                                )))
                                .child(TEXT_CAPTION.apply(muted(
                                    tr_format!("磁盘可用 {}", size(disk.available)),
                                    cx,
                                ))),
                        );
            }

            overview = overview.child(path_row(id, &r.root, r.exists, cx));

            if r.usage.skipped != 0 {
                overview = overview.child(status(
                    tr_format!(
                        "已跳过 {} 个链接、特殊文件或不可读取的条目。",
                        r.usage.skipped
                    ),
                    StatusTone::Warning,
                    cx,
                ));
            }

            storage = storage.child(overview);
        }

        body = body.child(storage);

        for (location, r) in &summary.reports {
            let id = location.id();
            let heading = self.detail_section(IconName::Folder, tr!("目录明细"), cx);
            #[cfg(target_os = "android")]
            let heading = heading.child(muted(location.title(), cx));
            let mut group = self.settings_panel(cx).gap_0().child(heading);
            let mut has_rows = false;

            for key in storage::CATEGORIES {
                let path = r.root.join(key);
                let entry = r.folders.iter().find(|f| f.path == path);

                if entry.is_none()
                    && (cfg!(target_os = "android")
                        || !matches!(key, "instances" | "minecraft" | "shared-game"))
                {
                    continue;
                }

                if has_rows {
                    group = group.child(div().h(STROKE_DIVIDER).bg(palette(cx).border));
                }

                has_rows = true;
                group = group.child(self.directory_group(
                    format!("{id}-{key}"),
                    label(key),
                    path,
                    entry,
                    cx,
                ));
            }

            if r.other.files > 0 {
                group = group.child(
                    line(cx)
                        .border_t(if has_rows {
                            STROKE_DIVIDER
                        } else {
                            gpui_kit::px(0.)
                        })
                        .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
                        // Reserve the chevron slot of the rows above.
                        .pr(ui_length(SPACE_S2 + ICON_INLINE))
                        .child(TEXT_BODY.apply(div().child(tr!("其他启动器数据"))))
                        .child(amount(r.other, cx)),
                );
            }

            if has_rows || r.other.files > 0 {
                body = body.child(group);
            }
        }

        body = body.child(TEXT_CAPTION.apply(muted(
            tr!("按文件大小统计。共享目录只计一次，已用空间包含磁盘上的其他文件。"),
            cx,
        )));

        if summary.busy {
            body = body.child(status(
                tr!("尚有下载任务，已保留全部下载缓存和断点。"),
                StatusTone::Warning,
                cx,
            ));
        } else if let Some(plan) = &summary.cleanup {
            body = body.child(self.cleanup_panel(plan.clone(), cx));
        }

        page.body(body)
    }

    fn cleanup_row(&self, plan: Arc<Cleanup>, cx: &Context<Self>) -> Div {
        let bytes = size(plan.bytes);
        let label = TEXT_BODY.apply(div().child(tr_format!("可清理下载缓存 {}", bytes)));
        let review = Button::new("directories-review", tr!("预览清理"))
            .tile()
            .variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(
                self.game_settings.directories.working,
            ))
            .on_click(cx.listener(move |view, _, window, cx| {
                let approved = plan.clone();
                let lines = vec![
                    tr_format!("将清理 {} 个文件，合计 {}", approved.files.len(), bytes),
                    approved
                        .data
                        .join("download-objects/v1")
                        .display()
                        .to_string(),
                ];
                view.confirm(
                    tr!("清理缓存"),
                    tr!("清理后重新下载相同内容可能需要联网。不会删除游戏文件、存档、备份记录或未完成的下载。").into(),
                    lines,
                    tr!("清理缓存"),
                    ButtonVariant::Danger,
                    window,
                    cx,
                    move |v, _, cx| v.scan_directories(Some(approved), cx),
                );
            }));

        row().justify_between().child(label).child(review)
    }

    fn cleanup_panel(&self, plan: Arc<Cleanup>, cx: &Context<Self>) -> Div {
        self.settings_panel(cx).child(self.cleanup_row(plan, cx))
    }

    fn directory_group(
        &self,
        id: String,
        title: &'static str,
        path: PathBuf,
        entry: Option<&Folder>,
        cx: &Context<Self>,
    ) -> Div {
        let page = self.game_settings.directories.expanded.get(&path).copied();
        let count = entry.map(|f| f.usage).unwrap_or_default();
        let toggle_path = path.clone();

        let label = if page.is_some() {
            tr!("收起")
        } else {
            tr!("展开")
        };

        let toggle = Button::with_content(
            id.clone(),
            format!("{label} - {title}"),
            row()
                .w_full()
                .justify_between()
                .child(
                    TEXT_BODY.apply(
                        div()
                            .min_w_0()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    ),
                )
                .child(row().gap(SPACE_S2).child(amount(count, cx)).child(
                    crate::design_system::inline_icon(if page.is_some() {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }),
                )),
        )
        .full_width()
        .fill_height(SETTINGS_RECORD_MIN_HEIGHT)
        .padding(SPACE_S4, SPACE_S1)
        .tile()
        .variant(ButtonVariant::Ghost)
        .on_click(cx.listener(move |v, _, _, cx| {
            let pages = &mut v.game_settings.directories.expanded;
            if pages.remove(&toggle_path).is_none() {
                pages.insert(toggle_path.clone(), 0);
            }

            cx.notify();
        }));
        let detail = page.map(|page| {
            let mut details = column().gap(SPACE_S2).pb(SPACE_S3).child(path_row(
                &id,
                &path,
                entry.is_some(),
                cx,
            ));

            let Some(entry) = entry else {
                return details.child(TEXT_CAPTION.apply(muted(tr!("该目录尚未创建。"), cx)));
            };

            let pages = entry.children.len().div_ceil(PAGE);
            let page = page.min(pages.saturating_sub(1));

            if pages > 1 {
                details = details.child(self.folder_pager(&id, &path, page, pages, cx));
            }

            for (i, sub) in entry
                .children
                .iter()
                .enumerate()
                .skip(PAGE * page)
                .take(PAGE)
            {
                let name = sub.path.file_name().unwrap_or_default().to_string_lossy();
                let instance = self
                    .library
                    .instances
                    .iter()
                    .find(|item| item.directory.as_ref() == Some(&sub.path));
                let name = instance.map_or_else(|| label_or_name(&name), |item| item.name.clone());
                let mut item = line(cx)
                    .child(TEXT_DETAIL.apply(div().min_w_0().flex_1().truncate().child(name)));
                let mut controls = row().gap(SPACE_S2).child(amount(sub.usage, cx));

                if let Some(instance) = instance {
                    controls = controls.child(self.directory_instance(instance.id, cx));
                } else {
                    controls =
                        controls.child(path_actions(&format!("{id}-{i}"), &sub.path, true, cx));
                }

                item = item.child(controls);
                details = details.child(item);
            }

            details
        });

        column()
            .gap_0()
            // Hover and focus reach past the text, which stays under the heading.
            .child(
                div()
                    .mx(ui_length(-(SPACE_S4 + STROKE_CONTROL)))
                    .child(toggle),
            )
            .child(disclosure_body(format!("{id}-detail"), detail))
    }

    fn directory_instance(&self, id: ItemId, cx: &Context<Self>) -> Button {
        Button::new(format!("directory-instance-{id}"), tr!("查看详情"))
            .tile()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(move |v, _, window, cx| {
                v.show_detail(id, Route::Settings, DetailTab::Overview, window, cx)
            }))
    }

    fn folder_pager(
        &self,
        id: &str,
        path: &Path,
        page: usize,
        pages: usize,
        cx: &Context<Self>,
    ) -> Div {
        let button = |next: bool| {
            let path = path.to_owned();

            Button::new(
                format!("{id}-{next}"),
                if next {
                    tr!("下一页")
                } else {
                    tr!("上一页")
                },
            )
            .tile()
            .variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(if next {
                page + 1 >= pages
            } else {
                page == 0
            }))
            .on_click(cx.listener(move |v, _, _, cx| {
                let index = if next {
                    (page + 1).min(pages - 1)
                } else {
                    page.saturating_sub(1)
                };

                v.game_settings
                    .directories
                    .expanded
                    .insert(path.clone(), index);
                cx.notify();
            }))
        };

        row()
            .justify_end()
            .child(button(false))
            .child(muted(format!("{} / {pages}", page + 1), cx))
            .child(button(true))
    }
}

fn label(key: &str) -> &'static str {
    match key {
        "instances" => tr!("实例目录"),
        "shared-game" => tr!("共享游戏目录"),
        "minecraft" => tr!("共用游戏文件"),
        "runtimes" => tr!("Java 运行时"),
        "download-objects" => tr!("下载复用缓存"),
        "download-parts" => tr!("未完成下载"),
        _ => tr!("其他启动器数据"),
    }
}

fn label_or_name(key: &str) -> String {
    match key {
        "game" => tr!("游戏目录").into(),
        "assets" => tr!("游戏资源").into(),
        "versions" => tr!("游戏版本").into(),
        "libraries" => tr!("依赖库").into(),
        "world-backups" => tr!("存档备份").into(),
        _ => key.to_owned(),
    }
}

fn amount(usage: Usage, cx: &App) -> Div {
    row()
        .gap(SPACE_S3)
        .child(TEXT_CAPTION.apply(muted(tr_format!("共 {} 个文件", usage.files), cx)))
        .child(
            TEXT_DETAIL.apply(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .min_w(ui_length(SETTINGS_DIRECTORY_SIZE_WIDTH))
                    .text_right()
                    .child(size(usage.bytes)),
            ),
        )
}

fn line(cx: &App) -> Div {
    row()
        .w_full()
        .min_w_0()
        .justify_between()
        .py(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).border)
}

fn path_row(id: &str, path: &Path, exists: bool, cx: &Context<AppShell>) -> Div {
    row()
        .gap(SPACE_S2)
        .child(
            TEXT_CAPTION.apply(
                muted(path.display().to_string(), cx)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            ),
        )
        .child(path_actions(id, path, exists, cx))
}

fn path_actions(id: &str, path: &Path, exists: bool, cx: &Context<AppShell>) -> Div {
    let copy = path.display().to_string();
    let actions = row().gap(SPACE_S1).child(
        Button::icon_only(format!("{id}-copy"), tr!("复制路径"), IconName::Copy)
            .variant(ButtonVariant::Ghost)
            .tile()
            .on_click(cx.listener(move |v, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                v.notify_success(tr!("已复制"), cx);
            })),
    );
    #[cfg(not(target_os = "android"))]
    {
        let target = path.to_owned();

        actions.child(
            Button::icon_only(format!("{id}-open"), tr!("打开目录"), IconName::FolderOpen)
                .tile()
                .variant(ButtonVariant::Ghost)
                .state(ButtonState::disabled_if(!exists))
                .on_click(cx.listener(move |v, _, _, cx| {
                    if matches!(
                        crate::minecraft::snapshots::directory(&target, false),
                        Ok(true)
                    ) {
                        cx.open_with_system(&target);
                    } else {
                        v.notify_error(tr!("目录不可用，请重新扫描。"), cx);
                    }
                })),
        )
    }
    #[cfg(target_os = "android")]
    {
        let _ = exists;
        actions
    }
}
