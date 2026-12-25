use super::AppShell;
use super::cards;
use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, StatusTone, disclosure_body, palette,
        progress, status, tokens::*,
    },
    desktop::{
        app_shell::Route,
        instances::{DetailTab, storage::size},
        widgets::{column, muted, row},
    },
    minecraft::storage::{self, Folder, Usage},
};
use gpui_kit::{
    App, ClipboardItem, Context, Div, FontWeight, ParentElement as _, Styled as _, div,
};
#[cfg(not(target_os = "android"))]
use gpui_kit::{
    InteractiveElement as _, StatefulInteractiveElement as _, component::tooltip::Tooltip,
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

                #[cfg(not(target_os = "android"))]
                if !result.errors.is_empty()
                    && view.route == Route::Settings
                    && view.settings_tab == super::SettingsTab::Directories
                {
                    crate::desktop::widgets::reset_scroll(&view.settings_scroll);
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
        let actions = row().gap(SPACE_S2);
        const ID: &str = "directories-scan";
        #[cfg(not(target_os = "android"))]
        if state.working {
            let spinner = crate::design_system::loading_spinner(ICON_INLINE, cx);
            let busy = Button::labeled_glyph(ID, tr!("正在处理"), spinner, ICON_INLINE)
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::Loading);
            return actions.child(busy);
        }
        #[cfg(target_os = "android")]
        let actions = actions.children(state.working.then(|| {
            crate::design_system::loading_indicator(
                "directories-working",
                tr!("正在检查存储空间"),
                cx,
            )
        }));

        actions.child(
            Button::labeled_icon(ID, tr!("重新扫描"), IconName::RefreshCw)
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(state.working))
                .on_click(cx.listener(|v, _, _, cx| v.scan_directories(None, cx))),
        )
    }

    pub(super) fn directories_stage_body(&self, width: f32, cx: &Context<Self>) -> Div {
        let body = cards::panel(cx).gap(ui_length(SPACE_S3));
        let Some(summary) = &self.game_settings.directories.result else {
            return body.child(TEXT_DETAIL.apply(muted(tr!("正在检查存储空间"), cx)));
        };

        self.directories_content(body, summary, width < 520., cx)
    }

    fn directories_content(
        &self,
        mut storage: Div,
        summary: &Summary,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        for error in &summary.errors {
            storage = storage.child(status(error.clone(), StatusTone::Danger, cx));
        }

        for (location, r) in &summary.reports {
            let id = location.id();

            #[cfg(target_os = "android")]
            {
                storage = storage.child(TEXT_H3.apply(div().child(location.title())));
            }

            let title = if cfg!(target_os = "android") {
                TEXT_LABEL
            } else {
                TEXT_H3
            };
            let mut overview = column().gap(SPACE_S2).child(
                row()
                    .justify_between()
                    .child(
                        title.apply(div().child(tr_format!("启动器占用 {}", size(r.usage.bytes)))),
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
                            used as f32 / disk.total.max(1) as f32,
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

        // Keep the cache action with the usage estimate, above long expanded folders.
        let cleanup = if summary.busy {
            Some(cache_busy(cx))
        } else {
            summary
                .cleanup
                .as_ref()
                .map(|plan| self.cleanup_row(plan.clone(), cx))
        };
        let mut body = cards::stack().child(storage.children(cleanup));

        for (location, r) in &summary.reports {
            let id = location.id();
            #[cfg(not(target_os = "android"))]
            let mut group = cards::panel(cx)
                .gap_0()
                .child(cards::heading(tr!("目录明细"), cx).pb(ui_length(SPACE_S2)));
            #[cfg(target_os = "android")]
            let mut group = self.settings_panel(cx).gap_0().child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(cards::heading(tr!("目录明细"), cx))
                    .child(TEXT_CAPTION.apply(muted(location.title(), cx))),
            );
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

                if has_rows && cfg!(target_os = "android") {
                    group = group.child(crate::design_system::Divider::Inline);
                }

                has_rows = true;
                group = group.child(self.directory_group(
                    format!("{id}-{key}"),
                    label(key),
                    path,
                    entry,
                    compact,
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
                        .child(TEXT_BODY.apply(div().min_w_0().child(tr!("其他启动器数据"))))
                        .child(amount(r.other, compact, cx)),
                );
            }

            if has_rows || r.other.files > 0 {
                #[cfg(not(target_os = "android"))]
                let group = group.child(storage_note(cx).pt(ui_length(SPACE_S2)));
                body = body.child(group);
            }
        }

        #[cfg(target_os = "android")]
        let body = body.child(storage_note(cx));

        body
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

        let actions = row().justify_between().flex_wrap();
        actions.child(label).child(review)
    }

    fn directory_group(
        &self,
        id: String,
        title: &'static str,
        path: PathBuf,
        entry: Option<&Folder>,
        compact: bool,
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
                .child(row().gap(SPACE_S2).child(amount(count, compact, cx)).child(
                    crate::design_system::inline_icon(if page.is_some() {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }),
                )),
        )
        .full_width()
        .fill_height(if cfg!(target_os = "android") {
            SETTINGS_RECORD_MIN_HEIGHT
        } else {
            BUTTON_LARGE
        })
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
            let mut details = column().gap(SPACE_S2).pb(SPACE_S3);
            #[cfg(not(target_os = "android"))]
            {
                details = details.pl(ui_length(SPACE_S3)).gap(ui_length(SPACE_S1));
            }
            details = details.child(path_row(&id, &path, entry.is_some(), cx));

            let Some(entry) = entry else {
                return details.child(TEXT_CAPTION.apply(muted(tr!("该目录尚未创建。"), cx)));
            };

            #[cfg(not(target_os = "android"))]
            if empty_folder(entry) {
                return details.child(TEXT_CAPTION.apply(muted(tr!("此目录暂无文件。"), cx)));
            }

            let (page, pages, range) = folder_page(entry.children.len(), page);

            if pages > 1 {
                details = details.child(self.folder_pager(&id, &path, page, pages, cx));
            }

            details.children(range.map(|index| {
                self.directory_child(format!("{id}-{index}"), &entry.children[index], compact, cx)
            }))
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

    fn directory_child(
        &self,
        key: String,
        folder: &Folder,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let instance = self
            .library
            .instances
            .iter()
            .find(|item| item.directory.as_ref() == Some(&folder.path));
        let title = instance.map_or_else(
            || {
                label_or_name(
                    &folder
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                )
            },
            |item| item.name.clone(),
        );
        let name = TEXT_DETAIL.apply(div().min_w_0().flex_1().truncate().child(title));
        #[cfg(not(target_os = "android"))]
        let name = name
            .id(format!("{key}-name"))
            .tooltip(path_hint(folder.path.display().to_string()));
        let amount = amount(folder.usage, compact, cx);

        let Some(instance) = instance else {
            let controls =
                row()
                    .gap(SPACE_S2)
                    .child(amount)
                    .child(path_actions(&key, &folder.path, true, cx));
            return line(cx).child(name).child(controls);
        };

        let id = instance.id;
        let key = format!("directory-instance-{id}");
        #[cfg(not(target_os = "android"))]
        let open = Button::with_content(
            key,
            format!("{} - {}", tr!("查看详情"), instance.name),
            row()
                .w_full()
                .child(name)
                .child(amount)
                .child(crate::design_system::inline_icon(IconName::ArrowUpRight)),
        )
        .full_width()
        .fill_height(BUTTON_MEDIUM)
        .padding(SPACE_S2, SPACE_S1)
        .variant(ButtonVariant::Ghost);
        #[cfg(target_os = "android")]
        let open = Button::new(key, tr!("查看详情")).variant(ButtonVariant::Outline);
        let open = open.tile().on_click(cx.listener(move |v, _, window, cx| {
            v.show_detail(id, Route::Settings, DetailTab::Overview, window, cx)
        }));

        #[cfg(not(target_os = "android"))]
        let item = div()
            .mx(ui_length(-(SPACE_S2 + STROKE_CONTROL)))
            .child(open);
        #[cfg(target_os = "android")]
        let item = line(cx)
            .child(name)
            .child(row().gap(SPACE_S2).child(amount).child(open));
        item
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

            let key = format!("{id}-{next}");
            let title = if next {
                tr!("下一页")
            } else {
                tr!("上一页")
            };
            #[cfg(target_os = "android")]
            let button = Button::new(key, title).variant(ButtonVariant::Outline);
            #[cfg(not(target_os = "android"))]
            let button = Button::icon_only(
                key,
                title,
                if next {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronLeft
                },
            )
            .variant(ButtonVariant::Ghost);

            button
                .tile()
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

fn storage_note(cx: &App) -> Div {
    TEXT_CAPTION.apply(muted(
        tr!("按文件大小统计。共享目录只计一次，已用空间包含磁盘上的其他文件。"),
        cx,
    ))
}

fn cache_busy(cx: &App) -> Div {
    status(
        tr!("尚有下载任务，已保留全部下载缓存和断点。"),
        StatusTone::Warning,
        cx,
    )
}

fn amount(usage: Usage, compact: bool, cx: &App) -> Div {
    let files = TEXT_CAPTION.apply(muted(tr_format!("共 {} 个文件", usage.files), cx));
    let bytes = TEXT_DETAIL.apply(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .min_w(ui_length(SETTINGS_DIRECTORY_SIZE_WIDTH))
            .text_right()
            .child(size(usage.bytes)),
    );
    if compact {
        column()
            .gap_0()
            .items_end()
            .flex_shrink_0()
            .child(bytes)
            .child(files)
    } else {
        row().gap(SPACE_S3).child(files).child(bytes)
    }
}

fn line(cx: &App) -> Div {
    row()
        .w_full()
        .min_w_0()
        .justify_between()
        .py(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).divider())
}

#[cfg(not(target_os = "android"))]
fn path_hint(path: String) -> impl Fn(&mut gpui_kit::Window, &mut App) -> gpui_kit::AnyView {
    move |window, cx| {
        Tooltip::new(path.clone())
            .max_w(ui_length(METRIC_NAME_HINT))
            .build(window, cx)
    }
}

fn path_row(id: &str, path: &Path, exists: bool, cx: &Context<AppShell>) -> Div {
    let path_text = path.display().to_string();
    let caption = TEXT_CAPTION.apply(muted(path_text.clone(), cx).flex_1().min_w_0().truncate());
    #[cfg(not(target_os = "android"))]
    let caption = caption
        .id(format!("{id}-path"))
        .text_ellipsis_start()
        .tooltip(path_hint(path_text));
    row()
        .gap(SPACE_S2)
        .child(caption)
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

#[cfg(not(target_os = "android"))]
fn empty_folder(entry: &Folder) -> bool {
    entry.usage.files == 0 && entry.usage.skipped == 0 && entry.children.is_empty()
}

// An expanded folder can shrink or disappear while a new scan is in flight.
fn folder_page(len: usize, requested: usize) -> (usize, usize, std::ops::Range<usize>) {
    let pages = len.div_ceil(PAGE);
    let page = requested.min(pages.saturating_sub(1));
    let first = page * PAGE;
    (page, pages, first..first.saturating_add(PAGE).min(len))
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn expanded_page_clamps_after_rescan_without_duplicating_entries() {
        assert_eq!(folder_page(PAGE + 1, 1), (1, 2, PAGE..PAGE + 1));
        assert_eq!(folder_page(PAGE, 1), (0, 1, 0..PAGE));
        assert_eq!(folder_page(0, 1), (0, 0, 0..0));
        assert_eq!(folder_page(3, usize::MAX), (0, 1, 0..3));
    }

    #[test]
    fn skipped_or_zero_byte_items_are_not_an_empty_folder() {
        let mut entry = Folder::default();
        assert!(empty_folder(&entry));

        entry.usage.skipped = 1;
        assert!(!empty_folder(&entry));

        entry.usage.skipped = 0;
        entry.usage.files = 1;
        assert!(!empty_folder(&entry));

        entry.usage.files = 0;
        entry.children.push(Folder::default());
        assert!(!empty_folder(&entry));
    }
}
