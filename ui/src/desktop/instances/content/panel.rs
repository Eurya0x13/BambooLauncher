//! The four installed content categories share one virtual list and one set of actions.
use super::super::management::{COPY_PATH_ONLY, Target, file_label, path_icon};
use super::*;
use crate::design_system::list_scrollbar;
use crate::desktop::{
    staging::{ToolbarSearch, filter_field},
    widgets::kind_icon,
};
use crate::minecraft::world::backup::Action;
use bamboo_ui_widgets::list::{ActionRow, ListRow};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement as _, StatefulInteractiveElement as _,
    component::tooltip::Tooltip, uniform_list,
};

// The tab already names this category. Fold its heading into the filters if the
// fixed controls would leave less than one complete touch row in the list.
fn fold_content_heading(height: f32, two_fields: bool) -> bool {
    let control = f32::from(BUTTON_MEDIUM);
    let heading = super::super::panel::panel_inset(true) + control + logical::SPACE_S2;
    let filters = if two_fields {
        control * 2. + logical::SPACE_S1
    } else {
        control
    };

    let reserved = heading + filters + logical::SPACE_S2 + logical::SPACE_S3;
    height < reserved + logical::CONTROL_TOUCH_MIN_TARGET
}

fn matches_query(query: &str, name: &str, file: &str, version: &str) -> bool {
    query.is_empty()
        || [name, file, version]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
}

struct ContentRows {
    // A search or a target-world filter can hide every row in a populated category.
    has_content: bool,
    /// Whether the selected target world has any row before the search applies.
    in_target: bool,
    items: Vec<(usize, ItemId)>,
}

fn add_label(kind: ResourceKind, compact: bool) -> (&'static str, IconName) {
    if !compact {
        return (tr!("添加"), IconName::Plus);
    }

    match kind {
        ResourceKind::World => (tr!("导入世界存档"), IconName::Download),
        ResourceKind::Texture => (tr!("添加材质包"), IconName::Plus),
        ResourceKind::Shader => (tr!("添加光影"), IconName::Plus),
        ResourceKind::Data => (tr!("添加数据包"), IconName::Plus),
        _ => (tr!("添加"), IconName::Plus),
    }
}

fn empty_note(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::Texture => tr!("浏览材质包或导入本地文件"),
        ResourceKind::Shader => tr!("浏览光影或导入本地文件"),
        ResourceKind::World => tr!("导入存档或管理备份"),
        ResourceKind::Data => tr!("为世界存档添加数据包"),
        _ => unreachable!(),
    }
}

/// Store only indices and stable IDs. The visible rows resolve the latest records at paint time.
fn matching_rows(
    instance: &Instance,
    kind: ResourceKind,
    world: Option<&str>,
    query: &str,
) -> ContentRows {
    if kind == ResourceKind::World {
        let items = instance
            .worlds
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let record = &item.record;
                matches_query(query, &record.name, &record.folder, "").then_some((i, item.id))
            })
            .collect();
        return ContentRows {
            has_content: !instance.worlds.is_empty(),
            in_target: !instance.worlds.is_empty(),
            items,
        };
    }

    let mut has_content = false;
    let mut in_target = false;
    let items = instance
        .assets
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let record = &item.record;
            if ResourceKind::from(record.kind) != kind {
                return None;
            }

            has_content = true;
            if kind == ResourceKind::Data && record.world.as_deref() != world {
                return None;
            }

            in_target = true;
            let version = record.release.as_ref().map_or("", |r| r.version.as_str());
            matches_query(query, &record.name, &record.filename, version).then_some((i, item.id))
        })
        .collect();
    ContentRows {
        has_content,
        in_target,
        items,
    }
}

impl AppShell {
    pub(in crate::desktop::instances) fn content_page(
        &self,
        page: PageScaffold,
        instance: &Instance,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let compact = self.appearance.compact;
        let state = &self.detail.content;
        if let Some(backups) = &state.backups {
            return self.world_backups(page, instance, backups, cx);
        }
        let id = instance.id;
        let kind = state.kind;
        let world = self.selected_content_world(cx).and_then(|world| {
            instance
                .worlds
                .iter()
                .find(|w| w.id == world)
                .map(|w| w.record.folder.as_str())
        });
        let search = state.query.read(cx).value().trim().to_lowercase();
        let ContentRows {
            has_content,
            in_target,
            items,
        } = matching_rows(instance, kind, world, &search);
        let data = kind == ResourceKind::Data;
        let choose_world = data && state.world_options.len() > 1;
        // Keep the query editable when switching to an empty world.
        let show_search = in_target || (has_content && !search.is_empty());
        let fold = compact
            && (show_search || choose_world)
            && fold_content_heading(height, show_search && choose_world);
        let separate = compact && choose_world && !fold;

        let target = match state.world_options.as_ref() {
            [only] if data => Some(TEXT_DETAIL.apply(muted(only.text(), cx).min_w_0().truncate())),
            _ => None,
        };
        let count = items.len();
        let actions = row().flex_shrink_0().gap(ui_length(SPACE_S2));
        #[cfg(not(target_os = "android"))]
        let actions = {
            let (key, label, glyph) = ("import-local-content", tr!("导入"), IconName::Download);
            let import = if compact {
                Button::icon_only(key, label, glyph)
            } else {
                Button::labeled_icon(key, label, glyph)
            };
            actions.child(
                import
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(self.instance_busy(id)))
                    .on_click(cx.listener(|view, _, window, cx| view.pick_incoming(window, cx))),
            )
        };
        let world_tab = kind == ResourceKind::World;
        let actions = actions
            .children((compact && world_tab).then(|| self.content_backups_button(id, true, cx)))
            .child(self.content_add(id, kind, compact && (has_content || choose_world), cx));

        let mut query = show_search.then(|| {
            let input =
                ToolbarSearch::new("installed-content-query", tr!("搜索内容"), &state.query);
            div().flex_1().min_w_0().child(input.render(false))
        });
        let back = self.world_data_back(cx);
        let has_back = back.is_some();
        let show_fields = show_search || choose_world || has_back || (!compact && world_tab);
        let fields = show_fields.then(|| {
            row()
                .gap(ui_length(if compact { SPACE_S1 } else { SPACE_S2 }))
                .when(!has_content, |bar| bar.justify_end())
                .children(back)
                .when(!separate, |bar| bar.children(query.take()))
                .children(choose_world.then(|| {
                    filter_field(
                        "content-world",
                        tr!("目标存档"),
                        &state.world,
                        state.world_options.clone(),
                        cx,
                    )
                    .when_else(
                        separate,
                        |field| field.flex_1(),
                        |field| {
                            field
                                .w(ui_length(METRIC_WORLD_PICKER))
                                .max_w(gpui_kit::relative(0.5))
                        },
                    )
                }))
                .children(
                    (!compact && world_tab).then(|| self.content_backups_button(id, false, cx)),
                )
        });
        let fields = fields.map(|bar| {
            // A narrow target selector and search need independent lines.
            bar.when_some(query, |bar, field| {
                column()
                    .gap(ui_length(SPACE_S1))
                    .child(bar)
                    .child(row().child(field))
            })
        });

        let page = if fold {
            let minimum = logical::CONTROL_TOUCH_MIN_TARGET + f32::from(BUTTON_MEDIUM + SPACE_S2);
            let padding = ((height - minimum) * 0.5).clamp(0., logical::SPACE_S1);
            let padding = gpui_kit::px(padding);
            // Leave the input room for its prefix, text and clear button. Very narrow
            // windows can pan the toolbar without scrolling the installed items.
            let mut minimum_width = METRIC_TOOLBAR_SEARCH_MIN;
            if show_search && choose_world {
                minimum_width += METRIC_TOOLBAR_SEARCH_MIN + SPACE_S1;
            }
            if has_back {
                minimum_width += BUTTON_MEDIUM + SPACE_S1;
            }

            // The action group follows the filters and count. A return from
            // Discover may restore focus after the window became narrower.
            let focused = state.browse_focus.is_focused(window).then_some(2);
            let scroll = crate::desktop::widgets::toolbar_scroll(
                "installed-content-pan",
                focused,
                window,
                cx,
            );
            let toolbar = row()
                .id("installed-content-toolbar")
                // Keep horizontal drags here out of the detail tab pager underneath.
                .occlude()
                .w_full()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&scroll)
                .pt(ui_length(padding))
                .gap(ui_length(SPACE_S2))
                .children(fields.map(|bar| bar.flex_1().min_w(ui_length(minimum_width))))
                .child(TEXT_DETAIL.apply(muted(count.to_string(), cx).flex_none()))
                .child(actions);

            page.headerless()
                .body_header(Some(toolbar))
                .body_bottom(padding)
        } else {
            page.title_count(count)
                .title_companion(target)
                .actions(actions)
                .body_header(fields)
        };

        if items.is_empty() {
            let searched = in_target;
            let note = if data && has_content && world.is_none() && compact {
                tr!("这里显示保存在实例中的数据包，可复制路径后手动导入。")
            } else {
                empty_note(kind)
            };
            let (glyph, message) = if searched {
                (IconName::Search, tr!("没有匹配的内容。"))
            } else {
                (kind_icon(kind), tr!("此分类暂无已安装内容。"))
            };
            let body = self.installed_blank(
                glyph,
                message,
                (!searched).then_some(note),
                show_search.then(|| self.clear_content_button(cx)),
                compact,
                cx,
            );
            return page
                .when(compact, |page| page.body_bottom(SPACE_S2))
                .fixed_body()
                .body(body);
        }

        let row_height = if compact {
            logical::CONTROL_TOUCH_MIN_TARGET
        } else {
            60.
        };
        let list = self.content_list(id, kind, items, row_height, compact, cx);
        let body = page.fixed_body().body(list);
        if compact {
            return body;
        }
        let hint = if kind == ResourceKind::Data && world.is_none() && COPY_PATH_ONLY {
            tr!("这里显示保存在实例中的数据包，可复制路径后手动导入。")
        } else if kind == ResourceKind::Data && world.is_none() {
            tr!("这里显示保存在实例中的数据包，可通过「定位文件」在游戏中手动导入。")
        } else {
            kind.content_hint()
        };
        let caption = TEXT_CAPTION.apply(muted(hint, cx));
        body.footer(caption)
    }

    fn content_list(
        &self,
        id: ItemId,
        kind: ResourceKind,
        items: Vec<(usize, ItemId)>,
        row_height: f32,
        stage: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let list = uniform_list(
            "installed-content-list",
            items.len(),
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                let Some(instance) = view.library.instance(id) else {
                    return Vec::new();
                };
                range
                    .map(|i| {
                        let cell =
                            view.content_cell(instance, kind, items[i], row_height, stage, cx);
                        Self::installed_slot(i, row_height, stage, cx)
                            .when(stage, |line| line.py(ui_length(SPACE_MICRO)))
                            .children(cell)
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0();

        list_scrollbar(list, &self.detail.content.list)
            .flex_1()
            .min_h_0()
            // Touch feedback and the scrollbar use the panel gutters.
            .when(stage, |list| {
                list.ml(ui_length(-SPACE_TIGHT)).mr(ui_length(-SPACE_S3))
            })
            .into_any_element()
    }

    fn content_add(
        &self,
        id: ItemId,
        kind: ResourceKind,
        compact: bool,
        cx: &Context<Self>,
    ) -> Button {
        let (label, glyph) = add_label(kind, self.appearance.compact);
        let button = if compact {
            Button::icon_only("browse-instance-content", label, glyph)
        } else {
            Button::labeled_icon("browse-instance-content", label, glyph)
        };
        button
            .variant(ButtonVariant::Primary)
            .track_focus(&self.detail.content.browse_focus)
            .state(ButtonState::disabled_if(self.instance_busy(id)))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.browse_resources(kind, Some(id), window, cx)
            }))
    }

    fn content_backups_button(&self, id: ItemId, compact: bool, cx: &Context<Self>) -> Button {
        let (key, label, glyph) = ("world-backups", tr!("备份管理"), IconName::ArchiveRestore);
        let button = if compact {
            Button::icon_only(key, label, glyph)
        } else {
            Button::labeled_icon(key, label, glyph)
        };
        button
            .state(ButtonState::disabled_if(self.instance_busy(id)))
            .on_click(
                cx.listener(move |view, _, window, cx| {
                    view.run_backup(id, Action::List, window, cx)
                }),
            )
    }

    /// The way back from the data packs of one world to the world list.
    fn world_data_back(&self, cx: &Context<Self>) -> Option<Button> {
        self.detail.content.worlds.is_some().then(|| {
            Button::icon_only(
                "content-return-worlds",
                tr_format!("返回{}", tr!("世界存档")),
                IconName::ArrowLeft,
            )
            .variant(ButtonVariant::Tonal)
            .on_click(cx.listener(|view, _, window, cx| {
                view.dismiss_world_data(window, cx);
            }))
        })
    }

    fn clear_content_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detail
            .content
            .query
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.reset_content_scroll();
        cx.notify();
    }

    fn clear_content_button(&self, cx: &Context<Self>) -> Button {
        Button::new("clear-content-query", tr!("清除搜索"))
            .variant(ButtonVariant::AccentGhost)
            .on_click(cx.listener(|view, _, window, cx| view.clear_content_query(window, cx)))
    }

    fn content_cell(
        &self,
        instance: &Instance,
        kind: ResourceKind,
        (index, key): (usize, ItemId),
        row_height: f32,
        stage: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let id = instance.id;
        let world = kind == ResourceKind::World;
        let (target, name, info) = if world {
            let save = instance.worlds.get(index).filter(|w| w.id == key)?;
            (
                Target::World(key),
                &save.record.name,
                save.record.folder.clone(),
            )
        } else {
            let item = instance.assets.get(index).filter(|a| a.id == key)?;
            let r = &item.record;
            let version = r
                .release
                .as_ref()
                .map_or(tr!("本地文件"), |v| v.version.as_str());
            let info = if r.filename == r.name {
                version.to_owned()
            } else {
                format!("{version} · {}", r.filename)
            };
            (Target::Asset(key), &r.name, info)
        };
        let action = if world {
            tr!("查看数据包")
        } else {
            file_label()
        };
        let detail = name != &info;
        let tooltip = if detail {
            format!("{name} · {info}\n{action}")
        } else {
            format!("{name} · {action}")
        };
        let title = name.clone();
        // Phone rows drop the action label. A world without a file note uses it as one.
        let caption = if detail {
            Some(info)
        } else {
            stage.then(|| action.to_owned())
        };
        let c = palette(cx);
        let main = ActionRow {
            title,
            caption,
            icon: kind_icon(kind),
            action,
            glyph: if world {
                IconName::ChevronRight
            } else {
                path_icon()
            },
        }
        .button(("content-open", key), stage, row_height, c)
        .state(ButtonState::disabled_if(
            !world && instance.content_directory().is_none(),
        ))
        .on_click(cx.listener(move |view, _, window, cx| {
            if world {
                view.set_content_kind(ResourceKind::Data, Some(key), window, cx);
            } else {
                target.reveal(id, view, window, cx);
            }
        }));
        let more = Button::icon_only(("content-more", key), tr!("更多操作"), IconName::Ellipsis)
            .variant(ButtonVariant::Ghost);
        let line = ListRow::item(("content-row", key), row())
            .h_full()
            .gap(ui_length(SPACE_S1))
            .child(
                div()
                    .id(("content-info", key))
                    .flex_1()
                    .min_w_0()
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .child(main),
            )
            // On phones the overflow menu holds the backup action.
            .children((world && !stage).then(|| {
                Button::icon_only(("backup-world", key), tr!("备份"), IconName::ArchiveRestore)
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(
                        self.instance_busy(id) || instance.content_directory().is_none(),
                    ))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let Some(save) = view
                            .library
                            .instance(id)
                            .and_then(|i| i.worlds.iter().find(|w| w.id == key))
                        else {
                            return;
                        };
                        view.run_backup(id, Action::Save(save.record.folder.clone()), window, cx);
                    }))
            }))
            .child(target.overflow(id, name, more, cx));
        Some(target.wrap(id, name, line, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_content_panel_keeps_room_for_a_row() {
        assert!(fold_content_heading(118., false));
        assert!(fold_content_heading(118., true));
        assert!(!fold_content_heading(164., false));
        assert!(fold_content_heading(164., true));
        assert!(!fold_content_heading(206., true));
    }

    #[test]
    fn names_versions_and_files_are_searchable() {
        let fields = ("青竹", "MyPack.ZIP", "v2.3-RC");
        for term in ["", "青", "pack.zip", "2.3-rc"] {
            assert!(matches_query(term, fields.0, fields.1, fields.2));
        }
        assert!(!matches_query("2.4", fields.0, fields.1, fields.2));
    }

    #[test]
    fn search_misses_preserve_the_category_and_target() {
        use crate::desktop::{catalog::Loader, model::WorldSave};
        use crate::minecraft::world::WorldRecord;

        let mut instance = Instance::new(1, "Test".into(), "1.21".into(), Loader::Vanilla, None);
        for kind in ResourceKind::CONTENT {
            for text in ["", "missing"] {
                let rows = matching_rows(&instance, kind, None, text);
                assert!(!rows.has_content);
                assert!(rows.items.is_empty());
            }
        }

        instance.worlds.push(WorldSave {
            id: 2,
            record: WorldRecord {
                name: "Plains".into(),
                folder: "Plains".into(),
            },
        });
        let rows = matching_rows(&instance, ResourceKind::World, None, "missing");
        assert!(rows.has_content);
        assert!(rows.items.is_empty());
        assert!(!matching_rows(&instance, ResourceKind::Texture, None, "").has_content);
    }

    #[test]
    fn restored_copy_is_a_distinct_picker_target_even_with_the_same_alias() {
        use crate::desktop::{catalog::Loader, model::WorldSave};
        use crate::minecraft::world::WorldRecord;

        let mut instance = Instance::new(1, "Private".into(), "1.21".into(), Loader::Vanilla, None);
        let save = |id, folder: &str| WorldSave {
            id,
            record: WorldRecord {
                name: "Plains".into(),
                folder: folder.into(),
            },
        };
        let (only, _) = ContentPage::world_choices(&instance, None);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].value, None);

        instance.worlds.push(save(12, "Plains"));
        let (before, _) = ContentPage::world_choices(&instance, None);
        assert_eq!(before.len(), 2);

        instance.worlds.push(save(34, "Plains (2)"));
        let (after, selected) = ContentPage::world_choices(&instance, Some(34));
        assert_eq!(selected, Some(34));
        assert_eq!(after[0].value, None);
        assert_eq!(after[1].value, Some(12));
        assert_eq!(after[2].value, Some(34));
        assert_ne!(after[1].text(), after[2].text());

        instance.worlds.pop();
        let (_, selected) = ContentPage::world_choices(&instance, Some(34));
        assert_eq!(selected, None);
    }

    #[test]
    fn packs_from_different_worlds_and_unassigned_downloads_do_not_mix() {
        use crate::desktop::{catalog::Loader, model::InstalledAsset};
        use crate::minecraft::modrinth::{ContentKind, ContentRecord, PackDirectory};

        let mut instance = Instance::new(1, "Test".into(), "1.21".into(), Loader::Vanilla, None);
        for (id, world) in [(11, Some("a")), (18, None), (26, Some("b"))] {
            instance.assets.push(InstalledAsset {
                id,
                record: ContentRecord {
                    kind: ContentKind::DataPack,
                    folder: PackDirectory::DataPacks,
                    world: world.map(str::to_owned),
                    name: "Shared".into(),
                    filename: "Shared.zip".into(),
                    release: None,
                },
            });
        }
        let rows = |world| matching_rows(&instance, ResourceKind::Data, world, "shared");
        assert_eq!(rows(None).items, [(1, 18)]);
        assert_eq!(rows(Some("a")).items, [(0, 11)]);
        assert_eq!(rows(Some("b")).items, [(2, 26)]);
        let filtered = rows(Some("c"));
        assert!(filtered.has_content);
        assert!(!filtered.in_target);
        assert!(filtered.items.is_empty());
        let missing = matching_rows(&instance, ResourceKind::Data, Some("a"), "missing");
        assert!(missing.has_content);
        assert!(missing.in_target);
        assert!(missing.items.is_empty());
        assert!(!matching_rows(&instance, ResourceKind::Texture, None, "").has_content);
    }
}
