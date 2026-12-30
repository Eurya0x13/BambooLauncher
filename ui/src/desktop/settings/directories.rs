use super::AppShell;
use super::cards;
use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, StatusTone, chart::LinearGauge,
        loading_indicator, status, tokens::*,
    },
    desktop::{
        app_shell::Route,
        instances::{DetailTab, storage::size},
        staging::line_width,
        widgets::{column, muted, row},
    },
    minecraft::storage::{self, Folder, Usage},
};
use bamboo_ui_widgets::{
    pagination::Pagination,
    settings::{Section, SettingRow},
    storage::StorageChart,
};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, IntoElement, ParentElement as _, Styled as _, div,
};
use gpui_kit::{
    FontWeight, InteractiveElement as _, Pixels, RenderOnce, StatefulInteractiveElement as _,
    Window, component::tooltip::Tooltip, px,
};
use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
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
        let actions = row().gap(ui_length(SPACE_S2));
        actions.child(
            Button::labeled_icon("directories-scan", tr!("重新扫描"), IconName::RefreshCw)
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(state.result.is_none()))
                .loading(state.working && state.result.is_some())
                .loading_label(tr!("正在处理"))
                .on_click(cx.listener(|v, _, _, cx| v.scan_directories(None, cx))),
        )
    }

    pub(super) fn directories_stage_body(&self, cx: &Context<Self>) -> Div {
        let Some(summary) = &self.game_settings.directories.result else {
            return row().w_full().justify_center().child(loading_indicator(
                "directories-loading",
                tr!("正在检查存储空间"),
                cx,
            ));
        };

        let body = self.settings_panel(cx).gap(ui_length(SPACE_S3));
        self.directories_content(body, summary, cx)
    }

    fn directories_content(&self, mut storage: Div, summary: &Summary, cx: &Context<Self>) -> Div {
        for error in &summary.errors {
            storage = storage.child(status(error.clone(), StatusTone::Danger, cx));
        }

        let multiple_locations = summary.reports.len() > 1;
        for (location, r) in &summary.reports {
            let id = location.id();

            if multiple_locations {
                storage = storage.child(TEXT_H3.apply(div().child(location.title())));
            }

            // Use the same order as the detail rows, independent of filesystem enumeration.
            let mut parts: Vec<_> = storage::CATEGORIES
                .into_iter()
                .filter_map(|key| {
                    let path = r.root.join(key);
                    let folder = r.folders.iter().find(|f| f.path == path)?;
                    (folder.usage.bytes > 0).then_some((label(key), folder.usage.bytes))
                })
                .collect();
            if r.other.bytes > 0 {
                parts.push((tr!("其他启动器数据"), r.other.bytes));
            }

            let chart = StorageChart::new(
                id,
                tr!("启动器占用"),
                tr_format!("共 {} 个文件", r.usage.files),
                parts,
                size,
            );
            let mut overview = column().gap(ui_length(SPACE_S3)).child(chart);
            if let Some(disk) = &r.capacity
                && disk.total > 0
            {
                let used = disk.total.saturating_sub(disk.available);
                let gauge =
                    LinearGauge::new(format!("{id}-disk"), used as f64 / disk.total as f64 * 100.)
                        .label(tr!("磁盘已用空间"))
                        .value_suffix("%")
                        .min_label(tr_format!("磁盘已用 {} / {}", size(used), size(disk.total)))
                        .max_label(tr_format!("磁盘可用 {}", size(disk.available)));
                overview = overview.child(gauge);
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
            let heading = cards::heading(tr!("目录明细"), cx);
            let heading = if multiple_locations {
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(heading)
                    .child(TEXT_CAPTION.apply(muted(location.title(), cx)))
            } else {
                heading
            };
            let mut group = self.settings_section(cx).header(heading);
            let sizes = Rc::new(SizeColumn::new(&r.folders, r.other));

            for key in storage::CATEGORIES {
                let path = r.root.join(key);
                let entry = r.folders.iter().find(|f| f.path == path);

                if entry.is_none()
                    && (multiple_locations
                        || !matches!(key, "instances" | "minecraft" | "shared-game"))
                {
                    continue;
                }

                let usage = entry.map(|f| f.usage).unwrap_or_default();
                let record = DirectoryRecord::new(label(key), usage, &sizes);
                group = self.directory_group(group, format!("{id}-{key}"), record, path, entry, cx);
            }

            if r.other.files > 0 {
                group = group.child(DirectoryRecord::new(tr!("其他启动器数据"), r.other, &sizes));
            }

            if !group.is_empty() {
                body = body.child(group.build());
            }
        }

        column()
            .w_full()
            .gap(ui_length(SPACE_S2))
            .child(body)
            .child(storage_note(cx).px(ui_length(SPACE_S4)))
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
        group: Section,
        id: String,
        mut record: DirectoryRecord,
        path: PathBuf,
        entry: Option<&Folder>,
        cx: &Context<Self>,
    ) -> Section {
        let state = &self.game_settings.directories;
        let open = state.expanded.contains_key(&path);
        let action = if open { tr!("收起") } else { tr!("展开") };
        let title = record.title;
        record.disclosure = Some((id.clone(), open));
        let toggle_path = path.clone();
        let toggle = Button::with_content(id.clone(), format!("{action} - {title}"), record)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.game_settings.directories.toggle(
                    &toggle_path,
                    Instant::now(),
                    cx.reduce_motion(),
                );
                cx.notify();
            }));

        let mut details: Vec<AnyElement> = Vec::new();
        if let Some(page) = state.visible_page(&path, Instant::now()) {
            details.push(path_row(&id, &path, entry.is_some(), cx).into_any_element());
            if let Some(entry) = entry.filter(|folder| !empty_folder(folder)) {
                let (page, pages, range) = folder_page(entry.children.len(), page);
                if pages > 1 {
                    details.push(
                        self.folder_pager(&id, &path, page, pages, cx)
                            .into_any_element(),
                    );
                }

                let pager = Pagination::new(page, pages);
                for (slot, index) in range.enumerate() {
                    let child =
                        self.directory_child(format!("{id}-{index}"), &entry.children[index], cx);
                    details.push(
                        pager
                            .content(format!("{id}-row-{slot}"), child)
                            .into_any_element(),
                    );
                }
            } else {
                let note = if entry.is_some() {
                    tr!("此目录暂无文件。")
                } else {
                    tr!("该目录尚未创建。")
                };
                details.push(
                    TEXT_SETTINGS_SUPPORTING
                        .apply(muted(note, cx))
                        .into_any_element(),
                );
            }
        }

        group.child_disclosure(
            format!("{id}-detail"),
            open,
            self.settings_layout().action_row(toggle, SPACE_S0),
            details,
        )
    }

    fn directory_child(&self, key: String, folder: &Folder, cx: &Context<Self>) -> Div {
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
        let name = TEXT_SETTINGS_BODY.apply(div().min_w_0().truncate().child(title));
        let name = name
            .id(format!("{key}-name"))
            .tooltip(path_hint(folder.path.display().to_string()));
        let files = tr_format!("共 {} 个文件", folder.usage.files);
        let labels = column()
            .gap(ui_length(SPACE_S1))
            .min_w_0()
            .flex_1()
            .child(name)
            .child(TEXT_SETTINGS_SUPPORTING.apply(muted(files, cx)));
        let content = SettingRow::line()
            .min_h(ui_length(METRIC_SETTINGS_ROW_SUPPORTING))
            .py(ui_length(SPACE_S3))
            .child(labels);
        let tail = row()
            .flex_none()
            .gap(ui_length(SPACE_S2))
            .child(amount(folder.usage));
        let Some(instance) = instance else {
            return content.child(tail.child(path_actions(&key, &folder.path, true, cx)));
        };

        let id = instance.id;
        let key = format!("directory-instance-{id}");
        let open = Button::with_content(
            key,
            format!("{} - {}", tr!("查看详情"), instance.name),
            content.child(tail.child(crate::design_system::sized_icon(
                IconName::ArrowUpRight,
                ICON_COMPACT,
            ))),
        )
        .on_click(cx.listener(move |v, _, window, cx| {
            v.show_detail(id, Route::Settings, DetailTab::Settings, window, cx)
        }));

        self.settings_layout().action_row(open, SPACE_S0)
    }

    fn folder_pager(
        &self,
        id: &str,
        path: &Path,
        page: usize,
        pages: usize,
        cx: &Context<Self>,
    ) -> Div {
        let path = path.to_owned();
        Pagination::new(page, pages).simple(
            id,
            self.appearance.compact,
            cx,
            move |view, index, _, cx| {
                view.game_settings
                    .directories
                    .expanded
                    .insert(path.clone(), index);
                cx.notify();
            },
        )
    }
}

// One measured column per report. The largest byte count need not have
// the widest label, since the formatter changes units at each power of 1024.
struct SizeColumn {
    labels: Vec<String>,
    width: OnceCell<Pixels>,
}

impl SizeColumn {
    fn new(folders: &[Folder], other: Usage) -> Self {
        let labels = folders
            .iter()
            .map(|folder| folder.usage)
            .chain((other.files > 0).then_some(other))
            .map(|usage| size(usage.bytes))
            .collect();
        Self {
            labels,
            width: OnceCell::new(),
        }
    }

    fn width(&self, scale: f32, measure: impl Fn(&str) -> f32) -> Pixels {
        *self.width.get_or_init(|| {
            self.labels
                .iter()
                .fold(SETTINGS_DIRECTORY_SIZE_WIDTH, |width, label| {
                    width.max(px(measure(label).ceil() / scale))
                })
        })
    }
}

#[derive(IntoElement)]
struct DirectoryRecord {
    title: &'static str,
    usage: Usage,
    sizes: Rc<SizeColumn>,
    disclosure: Option<(String, bool)>,
}

impl DirectoryRecord {
    fn new(title: &'static str, usage: Usage, sizes: &Rc<SizeColumn>) -> Self {
        Self {
            title,
            usage,
            sizes: sizes.clone(),
            disclosure: None,
        }
    }
}

impl RenderOnce for DirectoryRecord {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        let width = self.sizes.width(scale, |text| {
            line_width(text, TEXT_SETTINGS_BODY.size * scale, &style, window)
        });

        let arrow = div().flex_none().size(ui_length(ICON_COMPACT)).children(
            self.disclosure
                .map(|(id, open)| SettingRow::arrow(id, open)),
        );
        let value = row()
            .flex_none()
            .gap(ui_length(SPACE_S2))
            .child(amount(self.usage).min_w(ui_length(width)))
            .child(arrow);

        // Let translated labels and counts decide where to wrap. Keep the
        // amount and disclosure together at the trailing edge on every line.
        let files = tr_format!("共 {} 个文件", self.usage.files);
        let summary = row()
            .max_w_full()
            .ml_auto()
            .justify_end()
            .flex_wrap()
            .gap_x(ui_length(SPACE_S4))
            .gap_y(ui_length(SPACE_S1))
            .child(TEXT_SETTINGS_SUPPORTING.label(
                div().text_color(crate::design_system::palette(cx).text_muted),
                files,
            ))
            .child(value);

        SettingRow::line()
            .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
            .py(ui_length(SPACE_S2))
            .flex_wrap()
            .gap_y(ui_length(SPACE_S1))
            .child(SettingRow::label(self.title, cx).max_w_full())
            .child(summary)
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
    TEXT_SETTINGS_FOOTNOTE.apply(muted(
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

fn amount(usage: Usage) -> Div {
    TEXT_SETTINGS_BODY.apply(div().flex_none().text_right().child(size(usage.bytes)))
}

fn path_hint(path: String) -> impl Fn(&mut gpui_kit::Window, &mut App) -> gpui_kit::AnyView {
    move |window, cx| {
        Tooltip::new(path.clone())
            .max_w(ui_length(METRIC_NAME_HINT))
            .build(window, cx)
    }
}

fn path_row(id: &str, path: &Path, exists: bool, cx: &Context<AppShell>) -> Div {
    let path_text = path.display().to_string();
    let caption =
        TEXT_SETTINGS_FOOTNOTE.apply(muted(path_text.clone(), cx).flex_1().min_w_0().truncate());
    let caption = caption
        .id(format!("{id}-path"))
        .text_ellipsis_start()
        .tooltip(path_hint(path_text));
    row()
        .gap(ui_length(SPACE_S2))
        .child(caption)
        .child(path_actions(id, path, exists, cx))
}

fn path_actions(id: &str, path: &Path, exists: bool, cx: &Context<AppShell>) -> Div {
    let copy = path.display().to_string();
    let actions = row().gap(ui_length(SPACE_S1)).child(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_share_a_minimum_even_when_the_directory_is_empty() {
        let column = SizeColumn::new(&[], Usage::default());
        assert_eq!(
            column.width(1., |_| unreachable!()),
            SETTINGS_DIRECTORY_SIZE_WIDTH
        );
        let sizes = SizeColumn::new(&[Folder::default()], Usage::default());
        assert_eq!(sizes.width(1., |_| 25.), SETTINGS_DIRECTORY_SIZE_WIDTH);
    }

    #[test]
    fn size_column_includes_read_only_data_and_measures_once_at_ui_scale() {
        let mut folder = Folder::default();
        folder.usage.bytes = 1024 * 1024 * 1024;
        let other = Usage {
            files: 1,
            bytes: 1023 * 1024 * 1024,
            ..Usage::default()
        };
        let sizes = SizeColumn::new(&[folder], other);
        let width = sizes.width(
            1.5,
            |label| if label == "1023.0 MiB" { 150.75 } else { 90. },
        );
        assert_eq!(width, px(151. / 1.5));
        assert_eq!(sizes.width(1.5, |_| unreachable!()), width);
    }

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
