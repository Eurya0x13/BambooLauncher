//! A single virtual list keeps the update groups and switches aligned.
use super::super::management::Target;
use super::*;
use crate::design_system::{Continuous as _, Curve, loading_spinner, sized_icon};
use crate::desktop::{home::Wings, widgets::menu};
use gpui_kit::{AnyElement, MouseButton};

const ROW: f32 = 50.;

#[derive(Clone, Copy)]
enum Extra {
    Audit,
    Import,
}

/// Release names often repeat the game version and the loader around the number.
fn brief(version: &str, game: &str) -> String {
    let kept: Vec<_> = version
        .split(['-', '+'])
        .filter(|part| {
            let part = part.to_lowercase();
            let part = part.strip_prefix("mc").unwrap_or(&part);

            part != game && !["fabric", "forge", "neoforge", "quilt"].contains(&part)
        })
        .collect();

    if kept.is_empty() {
        version.to_owned()
    } else {
        kept.join("-")
    }
}

impl AppShell {
    pub(in crate::desktop::instances) fn mods_panel(
        &self,
        page: PageScaffold,
        instance: &Instance,
        _wings: Wings,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let state = &self.detail.mods;
        let id = instance.id;

        if let Some(audit) = &state.audit {
            return self.mod_audit_page(page, id, audit, cx);
        }

        let mut page = page;
        let busy = self.instance_busy(id);
        let updates = &instance.mod_updates;
        let mut visible = state.visible_indexed(instance, cx);
        // Pending updates lead the list. The rest keep their order.
        visible.sort_by_key(|(_, item)| updates.available(item).is_none());
        let count = visible.len();

        if let Some((mod_id, _)) = &state.source_lookup {
            page.add_activity(PageActivity::new(
                ("mod-source-loading", *mod_id),
                tr!("正在识别模组来源…"),
            ));
        }

        let header = self.mod_filter_bar(instance, cx);
        let footer = if state.picking {
            let items: Vec<_> = visible.iter().map(|(_, item)| *item).collect();
            self.mod_batch_bar(id, &items, updates, busy, cx)
        } else {
            self.mod_panel_footer(instance, count, busy, cx)
        };
        let mods_dir = instance
            .content_directory()
            .map(|dir| dir.join("game/mods"));
        let is_empty = visible.is_empty();
        let body = if is_empty {
            let message = if instance.mods.is_empty() {
                tr!("此实例尚未安装模组。")
            } else if state.filter == ModFilter::Updates {
                tr!("已识别的模组暂无可用更新。")
            } else {
                tr!("没有符合筛选条件的模组。")
            };
            div()
                .child(self.detail_empty(IconName::Puzzle, message, cx))
                .into_any_element()
        } else {
            let pending = visible
                .iter()
                .take_while(|(_, item)| updates.available(item).is_some())
                .count();
            let mut slots = Vec::with_capacity(count + 2);
            for (pos, (index, item)) in visible.into_iter().enumerate() {
                if pending > 0 && (pos == 0 || pos == pending) {
                    slots.push(None);
                }
                slots.push(Some((index, item.id)));
            }
            let rows = gpui_kit::uniform_list(
                "installed-mods-list",
                slots.len(),
                cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                    let Some(instance) = view.library.instance(id) else {
                        return Vec::new();
                    };

                    range
                        .map(|line_index| {
                            let row = row().h(ui_length(px(ROW))).w_full();
                            if let Some((index, mod_id)) = slots[line_index] {
                                let item = instance.mods.get(index).filter(|m| m.id == mod_id);
                                return row.children(item.map(|item| {
                                    view.mod_cell(instance, item, mods_dir.as_deref(), cx)
                                }));
                            }

                            let first = line_index == 0;
                            let (title, total) = if first {
                                (tr!("可更新"), pending)
                            } else {
                                (tr!("其他模组"), count - pending)
                            };
                            row.gap(SPACE_S2)
                                .child(TEXT_LABEL.apply(div().child(title)))
                                .child(TEXT_CAPTION.apply(muted(total.to_string(), cx)))
                                .children((first && !view.detail.mods.picking).then(|| {
                                    div().ml_auto().child(
                                        Button::labeled_icon(
                                            "update-all-mods",
                                            tr!("全部更新"),
                                            IconName::ArrowUp,
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .state(ButtonState::disabled_if(
                                            view.instance_busy(id) || instance.directory.is_none(),
                                        ))
                                        .on_click(
                                            cx.listener(move |view, _, window, cx| {
                                                view.update_all_mods(id, window, cx);
                                            }),
                                        ),
                                    )
                                }))
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0();

            crate::design_system::list_scrollbar(rows, &state.list_scroll)
                .flex_1()
                .min_h_0()
                .into_any_element()
        };

        page.when(!is_empty, PageScaffold::fixed_body)
            .title_companion(Some(
                TEXT_DETAIL.apply(muted(tr_format!("{} 个", instance.mods.len()), cx)),
            ))
            .actions(self.mod_panel_actions(instance, busy, cx))
            .body_header(Some(header))
            .body(body)
            .footer(footer)
    }

    fn mod_panel_actions(&self, instance: &Instance, busy: bool, cx: &Context<Self>) -> Div {
        let id = instance.id;
        let picking = self.detail.mods.picking;
        let writable = !busy && instance.directory.is_some();
        let owner = cx.weak_entity();
        let more = Button::icon_only("mod-library-actions", tr!("更多操作"), IconName::Ellipsis)
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(!writable));
        let more = menu::attach(
            "mod-library-menu",
            more,
            MouseButton::Left,
            tr!("模组").to_owned(),
            move |popup, cx| {
                [
                    (Extra::Import, tr!("导入本地模组"), IconName::FolderOpen),
                    (Extra::Audit, tr!("检查依赖"), IconName::Search),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (action, label, glyph))| {
                    let owner = owner.clone();

                    menu::entry(
                        index,
                        label,
                        glyph,
                        false,
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| match action {
                                Extra::Audit => view.audit_mods(id, cx),
                                Extra::Import => view.pick_local_mods(id, window, cx),
                            });
                        },
                    )
                })
                .collect()
            },
        );

        row()
            .flex_shrink_0()
            .gap(SPACE_S2)
            .child(
                Button::labeled_icon(
                    "pick-mods",
                    if picking {
                        tr!("完成多选")
                    } else {
                        tr!("多选")
                    },
                    IconName::ListChecks,
                )
                .selected(picking)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if picking {
                        view.clear_mod_selection(cx);
                    } else {
                        view.detail.mods.picking = true;
                        cx.notify();
                    }
                })),
            )
            .child(
                Button::labeled_icon("add-mod", tr!("添加模组"), IconName::Plus)
                    .variant(ButtonVariant::Primary)
                    .track_focus(&self.detail.mods.browse_focus)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.browse_resources(ResourceKind::Mod, Some(id), window, cx)
                    })),
            )
            .child(more)
    }

    fn update_all_mods(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };
        let targets: HashSet<_> = instance
            .mods
            .iter()
            .filter(|item| instance.mod_updates.available(item).is_some())
            .map(|item| item.id)
            .collect();

        // The batch action works on what the list shows, so reveal every update first.
        let query = self.detail.mods.query.clone();
        query.update(cx, |query, cx| query.set_value("", window, cx));
        self.detail.mods.filter = ModFilter::Updates;
        let previous = std::mem::replace(&mut self.detail.mods.selected, targets);
        self.apply_mod_action(id, ModAction::Update, None, window, cx);
        self.detail.mods.selected = previous;
        self.prune_mod_selection(cx);
        cx.notify();
    }

    fn filter_mods(&mut self, id: ItemId, filter: ModFilter, cx: &mut Context<Self>) {
        self.detail.mods.filter = filter;

        if filter == ModFilter::Updates {
            self.check_mod_updates(id, false, cx);
        }

        self.prune_mod_selection(cx);
        reset_scroll(&self.detail.scroll);
        self.detail
            .mods
            .list_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    fn mod_filter_bar(&self, instance: &Instance, cx: &Context<Self>) -> Div {
        let state = &self.detail.mods;
        let id = instance.id;
        let c = palette(cx);
        let updates = instance.available_mod_updates();
        let disabled = instance.mods.iter().filter(|item| !item.enabled).count();
        let numbered = |label: &str, count: usize| match count {
            0 => label.to_owned(),
            _ => format!("{label} {count}"),
        };
        let mut chips = vec![
            (ModFilter::All, tr!("全部").to_owned()),
            (
                ModFilter::Enabled,
                numbered(tr!("已启用"), instance.mods.len() - disabled),
            ),
            (ModFilter::Disabled, numbered(tr!("已停用"), disabled)),
        ];
        if state.filter == ModFilter::Updates {
            chips.push((ModFilter::Updates, numbered(tr!("可更新"), updates)));
        }

        row()
            .gap(SPACE_S2)
            .child(div().flex_1().min_w_0().child(search_field_on(
                "mod-search",
                tr!("搜索模组"),
                false,
                &state.query,
                c.surface_raised,
                cx,
            )))
            .children(chips.into_iter().map(|(filter, label)| {
                let active = state.filter == filter;
                Button::new(("mod-filter", filter as usize), label)
                    .selected(active)
                    .on_click(cx.listener(move |view, _, _, cx| view.filter_mods(id, filter, cx)))
            }))
    }

    fn mod_batch_bar(
        &self,
        id: ItemId,
        visible: &[&InstalledMod],
        updates: &ModUpdates,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.detail.mods;
        let c = palette(cx);
        let marks: Vec<_> = visible.iter().map(|item| item.id).collect();
        let chosen: Vec<_> = visible
            .iter()
            .filter(|item| state.selected.contains(&item.id))
            .collect();
        let all = !chosen.is_empty() && chosen.len() == visible.len();

        row()
            .gap(SPACE_S2)
            .min_h(ui_length(px(40.)))
            .px(SPACE_S2)
            .bg(c.surface_raised)
            .g2(Curve::Control)
            .child(checkbox(
                "select-visible-mods",
                tr!("全选当前结果"),
                all,
                !chosen.is_empty() && !all,
                busy || visible.is_empty(),
                cx.listener(move |view, select: &bool, _, cx| {
                    if *select {
                        view.detail.mods.selected.extend(&marks);
                    } else {
                        view.detail.mods.selected.clear();
                    }

                    cx.notify();
                }),
            ))
            .child(TEXT_LABEL.apply(div().flex_1().child(tr_format!("已选 {} 项", chosen.len()))))
            .children(ModAction::ALL.into_iter().map(|(action, key, label, _)| {
                Button::new(key, tr!(label))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(
                        busy || !chosen.iter().any(|item| action.applies(item, updates)),
                    ))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.apply_mod_action(id, action, None, window, cx)
                    }))
            }))
    }

    fn mod_cell(
        &self,
        instance: &Instance,
        item: &InstalledMod,
        directory: Option<&std::path::Path>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let state = &self.detail.mods;
        let c = palette(cx);
        let id = instance.id;
        let mod_id = item.id;
        let busy = self.instance_busy(id);
        let updates = &instance.mod_updates;
        let identified = updates.identified(item);
        let project = identified.map_or(item.record.project_id.as_str(), |info| {
            info.current.project_id.as_str()
        });
        let current = identified.map_or_else(
            || match item.record.version.as_str() {
                "" => tr!("本地文件").to_owned(),
                "整合包随附" => tr!("整合包随附").to_owned(),
                version => version.to_owned(),
            },
            |info| info.current.version_number.clone(),
        );
        let available = updates.available(item);
        let version = match available {
            Some(next) => {
                let [from, to] = [&current, next].map(|text| brief(text, &instance.version));

                format!("{from} → {to}")
            }
            None => current,
        };
        let failure = match updates.results.get(&item.record.filename) {
            Some(ModCheckResult::Failed(error)) => Some(error.clone()),
            _ => None,
        };
        let picking = state.picking;
        let selected = state.selected.contains(&mod_id);
        let lead = if picking {
            checkbox(
                ("select-mod", mod_id),
                tr_format!("选择 {}", item.record.name),
                selected,
                false,
                busy,
                cx.listener(move |view, _: &bool, _, cx| view.pick_mod(mod_id, cx)),
            )
            .into_any_element()
        } else {
            toggle(
                ("toggle-mod", mod_id),
                tr_format!("启用 {}", item.record.name),
                item.enabled,
                busy,
                cx.listener(move |view, enabled: &bool, _, cx| {
                    view.set_mods_enabled(id, &[mod_id], *enabled, cx);
                }),
            )
            .into_any_element()
        };
        let tone = if available.is_some() {
            c.accent
        } else if failure.is_some() {
            c.danger
        } else {
            c.text_muted
        };
        let text = row()
            .w_full()
            .min_w_0()
            .gap(SPACE_S3)
            .when(!item.enabled, |row| row.opacity(0.5))
            .child(installed_mod_mark(directory, item, project, px(34.), cx).flex_shrink_0())
            .child(
                column()
                    .gap_0()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(ui_length(px(14.)))
                            .line_height(ui_length(px(19.)))
                            .font_weight(FontWeight::MEDIUM)
                            .child(item.record.name.clone()),
                    )
                    .child(TEXT_CAPTION.apply(muted(item.record.filename.clone(), cx).truncate())),
            );
        let label = if picking {
            tr_format!("选择 {}", item.record.name)
        } else {
            tr_format!("打开 {} 的项目页", item.record.name)
        };
        let open = Button::with_content(("open-mod-project", mod_id), label, text)
            .tile()
            .full_width()
            .padding(px(0.), px(0.))
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(move |view, _, _, cx| {
                if picking {
                    view.pick_mod(mod_id, cx);
                } else {
                    view.open_mod_project(id, mod_id, cx);
                }
            }));
        let file = directory.map(|dir| {
            let name = &item.record.filename;
            if item.enabled {
                dir.join(name)
            } else {
                dir.join(format!("{name}.disabled"))
            }
        });
        let more = (!picking).then(|| {
            let trigger = Button::animated(
                ("mod-actions", mod_id),
                tr_format!("{} 的更多操作", item.record.name),
                180,
                move |f| {
                    row()
                        .justify_center()
                        .size(ui_length(px(28.)))
                        .bg(c.surface_hover.opacity(f.hover))
                        .g2(Curve::Chip)
                        .text_color(c.text_muted.blend(c.text.opacity(f.hover)))
                        .child(sized_icon(IconName::Ellipsis, ICON_SMALL))
                },
            );

            Target::Mod(mod_id).overflow(id, &item.record.name, trigger, cx)
        });
        let mut lead = Some(div().flex_shrink_0().child(lead));
        let line = row()
            .group("installed-mod-row")
            .w_full()
            .gap(SPACE_S2)
            .h(ui_length(px(ROW)))
            .g2(Curve::Control)
            .when(selected && picking, |line| line.bg(c.surface_selected))
            .hover(|style| style.bg(c.surface_hover))
            .children(if picking { lead.take() } else { None })
            .child(div().flex_1().min_w_0().child(open))
            .child(
                div()
                    .relative()
                    .max_w(gpui_kit::relative(0.42))
                    .child(
                        TEXT_CAPTION
                            .apply(div().text_color(tone).truncate().child(version))
                            .when(!picking, |text| {
                                text.group_hover("installed-mod-row", |s| s.opacity(0.))
                            }),
                    )
                    .min_w(ui_length(px(if picking { 0. } else { 80. })))
                    .when(!picking, |r| {
                        r.child(
                            row()
                                .absolute()
                                .right_0()
                                .top(px(-9.))
                                .opacity(0.)
                                .group_hover("installed-mod-row", |s| s.opacity(1.))
                                .children(file.map(|file| {
                                    Button::icon_only(
                                        ("mod-file", mod_id),
                                        super::super::management::file_label(),
                                        IconName::FolderOpen,
                                    )
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            super::super::management::show_file(&file, view, cx)
                                        },
                                    ))
                                }))
                                .children(more),
                        )
                    }),
            )
            .children(lead)
            .id(("installed-mod", mod_id))
            .role(Role::ListItem)
            .when_some(failure, |line, error| {
                line.aria_description(error.clone())
                    .tooltip(move |window, cx| Tooltip::new(error.clone()).build(window, cx))
            });

        Target::Mod(mod_id).wrap(id, &item.record.name, line, cx)
    }

    fn pick_mod(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let selected = &mut self.detail.mods.selected;
        if !selected.remove(&id) {
            selected.insert(id);
        }

        cx.notify();
    }

    fn mod_panel_footer(
        &self,
        instance: &Instance,
        count: usize,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = instance.id;
        let updates = &instance.mod_updates;
        let checking = matches!(updates.state, ModCheckState::Checking(_));
        let failed = updates
            .results
            .values()
            .filter(|result| matches!(result, ModCheckResult::Failed(_)))
            .count();
        let missing = updates
            .results
            .values()
            .filter(|result| matches!(result, ModCheckResult::Unidentified))
            .count();
        let can_check = !busy
            && !checking
            && !instance.mods.is_empty()
            && instance.directory.is_some()
            && modrinth::loader_code(instance.loader).is_some();
        let total = instance.mods.len();
        let mut summary = tr_format!("已显示 {count} / {total}", count = count, total = total);
        if checking {
            summary = tr_format!("正在检查模组更新 - {}/{}", updates.results.len(), total);
        } else {
            if missing != 0 {
                summary += &tr_format!(" - {missing} 个未识别", missing = missing);
            }
            if failed != 0 {
                summary += " - ";
                summary += &tr_format!("{} 个模组检查失败", failed);
            }
        }

        row()
            .justify_between()
            .pt(SPACE_S2)
            .relative()
            .child(crate::design_system::Divider::Top)
            .child(
                TEXT_CAPTION.apply(
                    row()
                        .id("mod-check-summary")
                        .role(Role::Status)
                        .gap(SPACE_S2)
                        .min_w_0()
                        .children(checking.then(|| loading_spinner(ICON_INLINE, cx)))
                        .child(muted(summary, cx).truncate()),
                ),
            )
            .child(
                Button::labeled_icon("check-mod-updates", tr!("检查更新"), IconName::RefreshCw)
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(!can_check))
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.check_mod_updates(id, true, cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::brief;

    #[test]
    fn update_labels_drop_the_game_and_loader() {
        assert_eq!(brief("mc1.20.1-0.11.4-fabric", "1.20.1"), "0.11.4");
        assert_eq!(brief("2.5.2+mc1.20.1", "1.20.1"), "2.5.2");
        assert_eq!(brief("1.6.2-beta.1", "1.20.1"), "1.6.2-beta.1");
        assert_eq!(brief("1.20.1", "1.20.1"), "1.20.1");
    }
}
