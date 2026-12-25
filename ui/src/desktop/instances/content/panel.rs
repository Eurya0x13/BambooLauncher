//! The four installed content categories share one virtual list and one set of actions.
use super::super::management::{Target, file_label};
use super::*;
use crate::design_system::{Continuous as _, Curve, animated_icon, list_scrollbar, sized_icon};
use crate::desktop::{
    staging::{field_face, filter_field, icon_ink, units},
    widgets::{kind_icon, menu},
};
use crate::minecraft::world::backup::Action;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, Role,
    StatefulInteractiveElement as _, component::tooltip::Tooltip, uniform_list,
};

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

fn add_label(kind: ResourceKind) -> (&'static str, IconName) {
    if !cfg!(target_os = "android") {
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
        compact: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let page = if compact {
            page.header_padding(SPACE_S1, SPACE_S1)
        } else {
            page
        };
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
        let stage = cfg!(target_os = "android") && self.appearance.staged;
        let ContentRows {
            has_content,
            in_target,
            items,
        } = matching_rows(instance, kind, world, &search);
        let data = kind == ResourceKind::Data;
        let separate = stage && data;
        let count = items.len();
        let actions = row().flex_shrink_0().gap(SPACE_S2);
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
        let actions =
            actions.child(self.content_add(id, kind, compact && (has_content || separate), cx));
        // Keep the current query editable when switching to an empty world.
        let show_search = in_target || (has_content && !search.is_empty());
        let mut query = show_search.then(|| {
            div().flex_1().min_w_0().child(Self::installed_search(
                "installed-content-query",
                tr!("搜索内容"),
                &state.query,
                stage,
                cx,
            ))
        });
        let fields = (has_content || data || kind == ResourceKind::World).then(|| {
            row()
                .gap(if stage { SPACE_S1 } else { SPACE_S2 })
                .when(!has_content, |bar| bar.justify_end())
                .children(self.world_data_back(cx))
                .when(!separate, |bar| bar.children(query.take()))
                .children(data.then(|| {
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
                    (kind == ResourceKind::World)
                        .then(|| self.content_backups_button(id, compact, cx)),
                )
        });
        let total = TEXT_DETAIL.apply(muted(tr_format!("{} 个", count), cx));
        let tools = |fields: Option<Div>, actions: Div| {
            row()
                .gap(SPACE_S2)
                .justify_end()
                .children(fields.map(|bar| bar.flex_1().min_w_0()))
                .child(actions)
        };
        let page = if stage {
            // Target and search each need a full line at phone widths.
            let header = column()
                .pt(ui_length(SPACE_S1))
                .gap(ui_length(SPACE_S1))
                .child(tools(fields, actions))
                .children(query.map(|field| row().child(field)));
            page.headerless().body_header(Some(header))
        } else if self.appearance.staged {
            page.title_companion(Some(total))
                .actions(actions)
                .body_header(fields)
        } else if compact {
            // Keep a whole row visible at 150% scale, even with the instance footer.
            let caption = format!("{} · {count}", kind.label());
            let picker = menu::attach_choices(
                "content-kind-picker",
                field_face("content-kind", caption, false, false, cx),
                tr!("内容"),
                ResourceKind::CONTENT.map(|item| Choice::new(item, item.label())),
                kind,
                cx.listener(|view, item, window, cx| {
                    view.open_content_category(*item, window, cx);
                }),
            );
            page.actions(div().w(ui_length(METRIC_WORLD_PICKER)).child(picker))
                .body_header(Some(tools(fields, actions)))
        } else {
            // The narrow layout doesn't have the scene's category tiles.
            let categories = ResourceKind::CONTENT;
            let labels = categories.map(|item| item.label());
            let tabs = crate::design_system::tabs(
                "installed-content-kinds",
                &labels,
                categories
                    .iter()
                    .position(|item| *item == kind)
                    .unwrap_or_default(),
                self.appearance.workspace_surface(cx).a,
                cx.listener(move |view, index: &usize, window, cx| {
                    view.open_content_category(categories[*index], window, cx);
                }),
                cx,
            );
            let head = row().justify_between().child(tabs).child(total);
            page.body_header(Some(
                column()
                    .gap(SPACE_S2)
                    .child(head)
                    .child(tools(fields, actions)),
            ))
        };
        if items.is_empty() {
            let searched = in_target;
            let note = if data && has_content && world.is_none() && stage {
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
                (!searched && (!compact || stage)).then_some(note),
                show_search.then(|| self.clear_content_button(cx)),
                compact,
                cx,
            );
            let page = if stage { page } else { page.fixed_body() };
            return page.body(body);
        }

        let row_height = if stage {
            // Two 46-unit touch rows and their dividers fit under two toolbar lines.
            48.
        } else if compact {
            50.
        } else {
            60.
        };
        let list = self.content_list(id, kind, items, row_height, stage, cx);
        let body = page.fixed_body().body(list);
        if compact {
            return body;
        }
        let hint = if kind == ResourceKind::Data && world.is_none() && cfg!(target_os = "android") {
            tr!("这里显示保存在实例中的数据包，可复制路径后手动导入。")
        } else if kind == ResourceKind::Data && world.is_none() {
            tr!("这里显示保存在实例中的数据包，可通过「定位文件」在游戏中手动导入。")
        } else {
            kind.content_hint()
        };
        let caption = TEXT_CAPTION.apply(muted(hint, cx));
        if self.appearance.staged {
            body.footer(caption)
        } else {
            body.body(caption.mt(SPACE_S2))
        }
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
        let (label, glyph) = add_label(kind);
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
            .variant(ButtonVariant::Ghost)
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
        let main = Button::animated(
            ("content-open", key),
            format!("{action} · {name}"),
            190,
            move |f| {
                let glyph = if world {
                    IconName::ChevronRight
                } else if cfg!(target_os = "android") {
                    IconName::Copy
                } else {
                    IconName::FolderOpen
                };
                let ink = icon_ink(c, f.hover);
                #[cfg(target_os = "android")]
                if stage {
                    let text = column()
                        .gap_0()
                        .child(TEXT_LABEL.apply(div().truncate().child(title)))
                        .children(caption.map(|caption| {
                            TEXT_CAPTION
                                .apply(div().text_color(c.text_muted).truncate().child(caption))
                        }));
                    return Self::stage_row(c, f, false, Some(kind_icon(kind)), text, glyph)
                        .h(units(row_height - 2.))
                        .overflow_hidden();
                }
                row()
                    .w_full()
                    .h(units(row_height - 4.))
                    .px(ui_length(SPACE_TIGHT))
                    .gap(ui_length(SPACE_COMPACT))
                    .bg(c.state_layer(c.surface, f.hover, f.depth))
                    .g2(Curve::Control)
                    .child(
                        div()
                            .size(ui_length(BUTTON_MEDIUM))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(c.control_surface())
                            .text_color(c.accent)
                            .g2(Curve::Control)
                            .child(animated_icon(kind_icon(kind), ICON_MEDIUM, f)),
                    )
                    .child(
                        column()
                            .flex_1()
                            .gap_0()
                            .child(TEXT_ACTION.apply(div().truncate().text_color(ink).child(title)))
                            .children(caption.map(|caption| {
                                TEXT_CAPTION.apply(
                                    div()
                                        .truncate()
                                        .text_ellipsis_start()
                                        .text_color(c.text_muted)
                                        .child(caption),
                                )
                            })),
                    )
                    .child(
                        row()
                            .flex_shrink_0()
                            .gap(SPACE_S1)
                            .text_color(c.text_muted)
                            .child(TEXT_DETAIL.apply(div().child(action)))
                            .child(sized_icon(glyph, ICON_INLINE)),
                    )
            },
        )
        .full_width()
        .focus_inside(Curve::Control)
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
        let line = row()
            .id(("content-row", key))
            .role(Role::ListItem)
            .w_full()
            .h_full()
            .gap(SPACE_S1)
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
