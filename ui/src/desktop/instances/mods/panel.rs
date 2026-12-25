//! Updates come first, without spending virtual list rows on group headings.
use super::super::management::Target;
use super::*;
use crate::design_system::{
    Continuous as _, Curve, NavigationMarker, action_glyph, checkbox, loading_spinner,
    search_field, sized_icon, toggle,
};
use crate::desktop::{
    assets::installed_mod_mark,
    catalog::ResourceKind,
    home::Wings,
    page_scaffold::PageActivity,
    staging::{line_width, units},
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, FontWeight, InteractiveElement as _, IntoElement, RenderOnce, Role,
    StatefulInteractiveElement as _, WeakEntity,
};

#[derive(Clone, Copy)]
struct RowMetrics {
    height: f32,
    version_width: f32,
    /// The phone panel moves status under the name and file actions into the menu.
    stage: bool,
}

/// Totals in the order of `ModFilter`.
fn mod_counts(instance: &Instance) -> [usize; 4] {
    let total = instance.mods.len();
    let disabled = instance.mods.iter().filter(|item| !item.enabled).count();
    [
        total,
        total - disabled,
        disabled,
        instance.available_mod_updates(),
    ]
}

#[derive(IntoElement)]
struct ModSearch {
    query: Entity<InputState>,
    compact: bool,
    panel_width: Option<f32>,
    stage: bool,
}

impl RenderOnce for ModSearch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label = tr!("搜索模组");
        let width = self.panel_width.unwrap_or_else(|| {
            f32::from(window.viewport_size().width) * 16. / f32::from(window.rem_size()) - 660.
        });
        let placeholder = if self.compact || width < 240. {
            tr!("搜索")
        } else if width < 340. {
            label
        } else {
            tr!("搜索模组名称、版本或文件名")
        };
        if self.query.read(cx).presentation().placeholder().as_ref() != placeholder {
            self.query.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }

        AppShell::installed_search("mod-search", label, &self.query, self.stage, cx)
    }
}

#[derive(IntoElement)]
struct ModFilters {
    owner: WeakEntity<AppShell>,
    instance: ItemId,
    selected: ModFilter,
    counts: [usize; 4],
    width: f32,
}

impl RenderOnce for ModFilters {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut c = palette(cx);
        c.text_muted = c.text;
        let marker =
            window.use_keyed_state("mod-filter-marker", cx, |_, _| NavigationMarker::default());
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let scale = f32::from(window.rem_size()) / 16.;
        let labels = ModFilter::ALL.map(|(_, key)| tr!(key));
        let mut labels =
            std::array::from_fn::<_, 4, _>(|i| format!("{} {}", labels[i], self.counts[i]));
        let measure =
            |text: &str| (line_width(text, px(14. * scale), &style, window) / scale).ceil();
        let mut widths = labels.each_ref().map(|s| measure(s));
        // Keep every filter reachable even with four-digit counts in English.
        if widths.iter().sum::<f32>() + 54. > self.width {
            for i in [1, 2, 0] {
                labels[i] = tr!(ModFilter::ALL[i].1).to_owned();
                widths[i] = measure(&labels[i]);
            }
        }
        let pad = ((self.width - widths.iter().sum::<f32>() - 6.) / 8.).clamp(4., 16.);
        let mut end = 0.;
        let slots = widths.map(|width| {
            let slot = [end, width + pad * 2.];
            end += slot[1] + 2.;
            slot
        });
        let mut frame =
            marker
                .read(cx)
                .frame(Some(slots[self.selected as usize]), px(0.), window, cx);
        frame.curve = Curve::Control;
        let marker = div()
            .absolute()
            .top_0()
            .left(units(frame.left))
            .w(units(frame.width))
            .h(ui_length(BUTTON_MEDIUM))
            .bg(c.text)
            .g2(frame.curve);
        let id = self.instance;
        row()
            .relative()
            .gap(ui_length(SPACE_MICRO))
            .h(ui_length(BUTTON_MEDIUM))
            .child(marker)
            .children(labels.into_iter().enumerate().map(|(i, label)| {
                let owner = self.owner.clone();
                let filter = ModFilter::ALL[i].0;
                let selected = self.selected == filter;
                let slot = slots[i];
                frame
                    .button(
                        ("mod-filter", i),
                        label.clone(),
                        slot,
                        selected,
                        c,
                        move |f| {
                            row()
                                .relative()
                                .top(px(f.depth))
                                .justify_center()
                                .w(units(slot[1]))
                                .h(ui_length(BUTTON_MEDIUM))
                                .whitespace_nowrap()
                                .text_size(ui_length(TEXT_BODY.size))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label)
                        },
                    )
                    .on_click(move |_, _, cx| {
                        if !selected {
                            let _ = owner.update(cx, |view, cx| view.filter_mods(id, filter, cx));
                        }
                    })
            }))
    }
}

pub(super) fn check_button(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    glyph: IconName,
    disabled: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);
    Button::animated(id, label, 200, move |motion| {
        row()
            .h(ui_length(BUTTON_MEDIUM))
            .gap(ui_length(SPACE_S2))
            .px(ui_length(SPACE_S2))
            .bg(c.surface_hover.opacity(motion.hover))
            .g2(Curve::Control)
            .text_color(if disabled { c.text_disabled } else { c.text })
            .whitespace_nowrap()
            .text_size(ui_length(TEXT_BODY.size))
            .font_weight(FontWeight::MEDIUM)
            .child(action_glyph(glyph, ui_length(ICON_SMALL), motion))
            .child(label)
    })
    .state(ButtonState::disabled_if(disabled))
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

// Only split a generated local name. The suffix is a display hint and is never
// used to identify a mod or to choose a release.
fn local_release(filename: &str) -> Option<(&str, &str)> {
    let stem = filename.strip_suffix(".jar")?;
    for (i, _) in stem.match_indices('-') {
        let release = &stem[i + 1..];
        let number = release.split(['-', '+']).next()?.trim_start_matches('v');
        let mut parts = number.split('.');
        if i > 0 && parts.clone().count() == 3 && parts.all(|s| s.parse::<u32>().is_ok()) {
            return Some((&stem[..i], release));
        }
    }

    None
}

pub(super) fn display_name(item: &InstalledMod) -> &str {
    let record = &item.record;
    if record.filename.strip_suffix(".jar") == Some(record.name.as_str())
        && let Some((name, _)) = local_release(&record.filename)
    {
        return name;
    }

    &record.name
}

fn group_findings(audit: &Audit) -> Vec<Vec<(usize, &diagnostics::Finding)>> {
    let mut groups: Vec<Vec<(usize, &diagnostics::Finding)>> = Vec::new();
    for (i, finding) in audit.findings.iter().enumerate() {
        if let Some(group) = groups
            .iter_mut()
            .find(|g| g[0].1.problem == finding.problem)
        {
            group.push((i, finding));
        } else {
            groups.push(vec![(i, finding)]);
        }
    }
    groups
}

impl AppShell {
    pub(in crate::desktop::instances) fn installed_search(
        id: &'static str,
        label: &'static str,
        query: &Entity<InputState>,
        stage: bool,
        cx: &App,
    ) -> AnyElement {
        if stage {
            let fill = palette(cx).control_surface();
            crate::design_system::search_field_on(id, label, false, query, fill, cx)
                .into_any_element()
        } else {
            search_field(id, label, false, query, cx).into_any_element()
        }
    }

    /// Align the gutter, dividers and scrollbar across all five virtual lists.
    pub(in crate::desktop::instances) fn installed_slot(
        index: usize,
        height: f32,
        stage: bool,
        cx: &App,
    ) -> Div {
        use gpui_kit::component::scroll::Scrollbar;
        row()
            .relative()
            .w_full()
            .h(units(height))
            .when_else(
                stage,
                |line| line.pr(ui_length(SPACE_TIGHT)),
                |line| line.pr(Scrollbar::width()),
            )
            .children((!stage || index > 0).then(|| {
                crate::desktop::instances::panel::panel_rule(cx)
                    .absolute()
                    .top_0()
                    .left(units(6.))
                    .when_else(
                        stage,
                        |line| line.right(units(6.)),
                        |line| line.right(Scrollbar::width()),
                    )
            }))
    }

    /// Names a nested page. Actions follow the title in the same row.
    pub(in crate::desktop::instances) fn installed_heading(
        back: Button,
        title: &'static str,
        note: Option<String>,
        cx: &App,
    ) -> Div {
        let text = column()
            .gap_0()
            .child(
                div()
                    .text_size(ui_length(TEXT_BODY.size))
                    .line_height(ui_length(TEXT_COMPACT.line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(note.map(|note| {
                muted(note, cx)
                    .text_size(ui_length(TEXT_CAPTION.size))
                    .line_height(ui_length(TEXT_CAPTION.line_height))
            }));

        row()
            .pt(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_S1))
            .child(div().flex_shrink_0().child(back))
            .child(
                div()
                    .id("page-title")
                    .role(Role::Heading)
                    .aria_level(1)
                    .flex_1()
                    .min_w_0()
                    .child(text),
            )
    }

    /// Empty and filtered lists share the same message, hint and recovery action.
    pub(in crate::desktop::instances) fn installed_blank(
        &self,
        glyph: IconName,
        message: &'static str,
        note: Option<&'static str>,
        clear: Option<Button>,
        compact: bool,
        cx: &App,
    ) -> Div {
        let stage = cfg!(target_os = "android") && self.appearance.staged;
        let c = palette(cx);
        let mods = self.detail.tab == super::super::DetailTab::Mods;
        let layout = if compact && !stage && !mods {
            row().flex_wrap()
        } else {
            column()
        };
        layout
            .w_full()
            .items_center()
            .gap(if compact && mods { SPACE_S1 } else { SPACE_S2 })
            .when_else(
                stage,
                |el| el.pt(ui_length(SPACE_S4)),
                |el| {
                    el.flex_1()
                        .min_h_0()
                        .justify_center()
                        .when(compact && mods && note.is_none(), |el| el.flex_row())
                },
            )
            .children((!compact || stage).then(|| {
                div()
                    .size(ui_length(if stage {
                        METRIC_CONTROL_ART
                    } else {
                        METRIC_MOD_ART
                    }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(c.control_surface())
                    .g2(Curve::Panel)
                    .text_color(c.accent)
                    .child(sized_icon(
                        glyph,
                        if stage {
                            ICON_MEDIUM
                        } else {
                            METRIC_MOD_ART * 0.5
                        },
                    ))
            }))
            .child(
                div()
                    .id("detail-empty")
                    .role(Role::Status)
                    .text_center()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(if stage {
                        ui_length(TEXT_LABEL.size)
                    } else {
                        ui_length(TEXT_H3.size)
                    })
                    .child(message),
            )
            .children(note.map(|note| {
                let text = muted(note, cx);
                if stage {
                    TEXT_CAPTION.apply(text.text_center())
                } else {
                    TEXT_DETAIL.apply(text)
                }
            }))
            .children(clear)
    }

    pub(super) fn mod_findings(
        &self,
        id: ItemId,
        audit: &Audit,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let stage = cfg!(target_os = "android") && self.appearance.staged;
        let c = palette(cx);
        let instance = self.library.instance(id);
        let directory = instance
            .and_then(Instance::content_directory)
            .map(|d| d.join("game/mods"));
        let installed: std::collections::HashMap<_, _> = instance
            .into_iter()
            .flat_map(|instance| &instance.mods)
            .filter(|m| m.enabled)
            .map(|m| (m.record.filename.as_str(), m))
            .collect();

        let mut body = column().gap(SPACE_S3);
        for group in group_findings(audit) {
            let first = group[0].1;
            let (glyph, color) = match first.problem {
                Problem::Unknown | Problem::ServerOnly | Problem::Unverified => {
                    (IconName::TriangleAlert, c.warning)
                }
                _ => (IconName::CircleX, c.danger),
            };
            let loader = first.problem == Problem::Loader;
            let heading = row()
                .gap(SPACE_S2)
                .min_h(ui_length(if stage {
                    METRIC_SECTION_LABEL
                } else {
                    BUTTON_MEDIUM
                }))
                .when(stage, |line| {
                    line.flex_wrap().text_size(ui_length(TEXT_LABEL.size))
                })
                .child(
                    div()
                        .text_color(color)
                        .child(sized_icon(glyph, ICON_INLINE)),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(first.problem.label()),
                )
                .child(TEXT_DETAIL.apply(muted(group.len().to_string(), cx)))
                .when(loader && !stage, |line| {
                    let label = format!("{} · {}", tr!("加载器"), first.detail);
                    line.child(TEXT_DETAIL.apply(muted(label, cx).ml_auto()))
                });
            let mut section = column().when(stage, |list| list.gap_0()).child(heading);
            for (index, finding) in group {
                let item = installed
                    .get(finding.file.as_str())
                    .copied()
                    .filter(|_| finding.problem != Problem::Duplicate);
                let file = item
                    .and_then(|_| directory.as_ref())
                    .map(|dir| dir.join(&finding.file));
                let mut details = column().min_w_0().gap(ui_length(SPACE_MICRO));
                if let Some(item) = item {
                    let name = display_name(item);
                    let version = match item.record.version.as_str() {
                        "" => local_release(&finding.file).map(|(_, v)| v),
                        "整合包随附" => None,
                        v => Some(v),
                    };
                    details = details
                        .child(
                            row()
                                .gap(SPACE_S2)
                                .flex_wrap()
                                .child(TEXT_LABEL.apply(div().child(name.to_owned())))
                                .children(
                                    version.map(|v| TEXT_CAPTION.apply(muted(v.to_owned(), cx))),
                                ),
                        )
                        .child(TEXT_CAPTION.apply(muted(finding.file.clone(), cx)));
                } else {
                    details = details.child(TEXT_LABEL.apply(div().child(finding.file.clone())));
                }
                if (stage || !loader) && !finding.detail.is_empty() {
                    details = details.child(TEXT_DETAIL.apply(div().child(finding.detail.clone())));
                }

                let repair = finding.repair.clone().map(|target| {
                    if self
                        .detail
                        .mods
                        .repair
                        .as_ref()
                        .is_some_and(|(i, _)| *i == index)
                    {
                        return row()
                            .gap(SPACE_S2)
                            .h(ui_length(BUTTON_MEDIUM))
                            .child(loading_spinner(ICON_INLINE, cx))
                            .child(TEXT_LABEL.apply(muted(tr!("查找修复"), cx)))
                            .into_any_element();
                    }

                    check_button(
                        ("find-mod-repair", index),
                        tr!("查找修复"),
                        IconName::Wrench,
                        busy,
                        cx,
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.find_repair(id, index, target.clone(), window, cx)
                    }))
                    .into_any_element()
                });
                let file = file.map(|file| {
                    Button::icon_only(
                        ("audit-file", index),
                        super::super::management::file_label(),
                        if stage {
                            IconName::Copy
                        } else {
                            IconName::FolderOpen
                        },
                    )
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        super::super::management::show_file(&file, view, cx)
                    }))
                });
                let line = if stage {
                    // Names and reasons take the whole width. The actions follow below.
                    let actions = (repair.is_some() || file.is_some()).then(|| {
                        row()
                            .justify_between()
                            .child(div().children(repair))
                            .children(file)
                    });
                    column()
                        .w_full()
                        .gap(ui_length(SPACE_MICRO))
                        .py(ui_length(SPACE_TIGHT))
                        .border_t(STROKE_DIVIDER)
                        .border_color(c.divider())
                        .child(details)
                        .children(actions)
                } else {
                    row()
                        .w_full()
                        .gap(SPACE_S2)
                        .py(ui_length(SPACE_TIGHT))
                        .child(details.flex_1())
                        .children(repair)
                        .children(file)
                };
                section = section.child(line);
            }
            body = body.child(section);
        }
        body
    }

    pub(in crate::desktop::instances) fn mods_panel(
        &self,
        page: PageScaffold,
        instance: &Instance,
        wings: Wings,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let width = wings.right / wings.scale - 2. * super::super::panel::PANEL_INSET;
        self.mod_workspace(page, instance, Some(width), cfg!(target_os = "android"), cx)
    }

    pub(in crate::desktop::instances) fn mod_workspace(
        &self,
        page: PageScaffold,
        instance: &Instance,
        panel_width: Option<f32>,
        compact: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let state = &self.detail.mods;
        let id = instance.id;

        if let Some(audit) = &state.audit {
            return self.mod_audit_page(page, id, audit, cx);
        }

        let mut page = page;
        let stage = cfg!(target_os = "android") && self.appearance.staged;
        let busy = self.instance_busy(id);
        let updates = &instance.mod_updates;
        let empty = instance.mods.is_empty();
        let wide = !compact && panel_width.is_none_or(|width| width >= 530.);
        let visible = state.visible_indexed(instance, cx);
        let count = visible.len();

        if let Some((mod_id, _)) = &state.source_lookup {
            page.add_activity(PageActivity::new(
                ("mod-source-loading", *mod_id),
                tr!("正在识别模组来源…"),
            ));
        }

        #[cfg(target_os = "android")]
        if matches!(updates.state, ModCheckState::Checking(_)) {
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

        let actions = if state.picking && compact {
            row().gap_0().into_any_element()
        } else if state.picking {
            let selected = state.selected.len();
            let mut summary = tr_format!("已选 {marked} 项", marked = selected);
            if selected != 0 && panel_width.is_some() {
                let enabled = visible
                    .iter()
                    .filter(|(_, item)| item.enabled && state.selected.contains(&item.id))
                    .count();
                summary += &format!(
                    "  ·  {} {}  ·  {} {}",
                    tr!("已启用"),
                    enabled,
                    tr!("已停用"),
                    selected - enabled
                );
            }
            row()
                .id("mod-selection-summary")
                .role(Role::Status)
                .min_w_0()
                .child(TEXT_LABEL.apply(div().truncate().child(summary)))
                .into_any_element()
        } else {
            self.mod_panel_actions(instance, busy, compact && !empty, cx)
                .into_any_element()
        };
        let batch = state.picking.then(|| {
            let items: Vec<_> = visible.iter().map(|(_, item)| *item).collect();
            self.mod_batch_bar(
                instance,
                &items,
                wide,
                compact,
                busy || instance.directory.is_none(),
                cx,
            )
        });

        // Preserve source order within each group. Only the row keys outlive this frame.
        let (pending, rest): (Vec<_>, Vec<_>) = visible
            .into_iter()
            .partition(|(_, item)| updates.available(item).is_some());
        let pending_count = pending.len();
        let footer = batch.unwrap_or_else(|| {
            self.mod_panel_footer(instance, count, busy, compact, pending_count, cx)
        });
        let mods_dir = instance
            .content_directory()
            .map(|dir| dir.join("game/mods"));
        let is_empty = count == 0;
        let body = if is_empty {
            self.mod_empty(instance, compact, cx).into_any_element()
        } else {
            let slots: Vec<_> = pending
                .into_iter()
                .chain(rest)
                .map(|(index, item)| (index, item.id))
                .collect();
            let metrics = RowMetrics {
                height: if compact { 46. } else { 60. },
                version_width: if wide { 142. } else { 94. },
                stage,
            };
            let rows = gpui_kit::uniform_list(
                "installed-mods-list",
                slots.len(),
                cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                    let Some(instance) = view.library.instance(id) else {
                        return Vec::new();
                    };

                    range
                        .map(|line_index| {
                            let (index, mod_id) = slots[line_index];
                            let item = instance.mods.get(index).filter(|m| m.id == mod_id);
                            let row = Self::installed_slot(line_index, metrics.height, stage, cx);
                            row.children(item.map(|item| {
                                view.mod_cell(instance, item, mods_dir.as_deref(), metrics, cx)
                            }))
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0();

            crate::design_system::list_scrollbar(rows, &state.list_scroll)
                .id("installed-mods")
                .role(Role::List)
                .aria_label(tr!("已安装模组"))
                .flex_1()
                .min_h_0()
                // Touch feedback and the scrollbar use the panel gutters.
                .when(stage, |list| {
                    list.ml(ui_length(-SPACE_TIGHT)).mr(ui_length(-SPACE_S3))
                })
                .into_any_element()
        };

        if compact {
            let buttons = row()
                .gap(ui_length(SPACE_MICRO))
                .when(stage && state.picking, |bar| bar.w_full())
                .when(empty, |bar| bar.justify_between())
                .child(actions)
                .child(footer);
            let split = stage
                && (state.picking
                    || panel_width
                        .is_some_and(|w| w < if pending_count > 0 { 410. } else { 362. }));
            let bar = if empty && !state.picking {
                buttons
            } else if split {
                let filters = self.mod_filter_bar(instance, panel_width, None, true, cx);
                let buttons = buttons.when(!state.picking, |buttons| {
                    let scope = tr!(ModFilter::ALL[state.filter as usize].1);
                    let summary = format!("{scope} · {count}");
                    row()
                        .gap(SPACE_S1)
                        .child(TEXT_LABEL.apply(muted(summary, cx).flex_1().min_w_0().truncate()))
                        .child(buttons)
                });
                column()
                    .gap(ui_length(SPACE_S1))
                    .child(filters)
                    .child(buttons)
            } else {
                self.mod_filter_bar(
                    instance,
                    panel_width,
                    Some(buttons.into_any_element()),
                    true,
                    cx,
                )
            };
            let page = if stage { page.headerless() } else { page };
            let page = page.body_header(Some(bar.when(stage, |bar| bar.pt(ui_length(SPACE_S1)))));
            return if stage && is_empty {
                page.body(body)
            } else {
                page.fixed_body().body(body)
            };
        }

        let actions = if panel_width.is_some() {
            page = page
                .title_companion(Some(
                    TEXT_DETAIL.apply(muted(tr_format!("{} 个", instance.mods.len()), cx)),
                ))
                .actions(actions);
            None
        } else {
            Some(actions)
        };

        let header = if empty && !state.picking {
            actions.map(|actions| row().child(actions))
        } else {
            Some(self.mod_filter_bar(instance, panel_width, actions, false, cx))
        };
        page.fixed_body()
            .body_header(header)
            .body(body)
            .body(footer.flex_shrink_0())
    }

    /// The reason for an empty list, and whether clearing the filters can help.
    fn mod_empty_message(&self, instance: &Instance, cx: &Context<Self>) -> (&'static str, bool) {
        let state = &self.detail.mods;
        let empty = instance.mods.is_empty();
        let updates = &instance.mod_updates;
        let searching = !state.query.read(cx).value().trim().is_empty();
        let checking = state.filter == ModFilter::Updates
            && matches!(updates.state, ModCheckState::Checking(_));
        let message = if empty {
            tr!("此实例尚未安装模组。")
        } else if checking {
            tr!("正在检查更新…")
        } else if !searching
            && state.filter == ModFilter::Updates
            && matches!(updates.state, ModCheckState::Complete)
        {
            if updates
                .results
                .values()
                .any(|result| matches!(result, ModCheckResult::Failed(_)))
            {
                tr!("已检查成功的模组暂无更新。")
            } else {
                tr!("已识别的模组暂无可用更新。")
            }
        } else {
            tr!("没有符合筛选条件的模组。")
        };
        (message, !empty && !checking)
    }

    fn clear_mod_filters_button(&self, id: ItemId, cx: &Context<Self>) -> Button {
        Button::new("clear-mod-filters", tr!("清除筛选"))
            .variant(ButtonVariant::AccentGhost)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.detail
                    .mods
                    .query
                    .update(cx, |input, cx| input.set_value("", window, cx));
                view.filter_mods(id, ModFilter::All, cx);
            }))
    }

    fn mod_empty(&self, instance: &Instance, compact: bool, cx: &Context<Self>) -> Div {
        let empty = instance.mods.is_empty();
        let (message, clearable) = self.mod_empty_message(instance, cx);
        self.installed_blank(
            if empty {
                IconName::Puzzle
            } else {
                IconName::Search
            },
            message,
            empty.then(|| tr!("浏览模组或导入本地文件")),
            clearable.then(|| self.clear_mod_filters_button(instance.id, cx)),
            compact,
            cx,
        )
    }

    fn mod_import_button(
        &self,
        id: ItemId,
        blocked: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Button {
        let (key, label, glyph) = ("import-local-mod", tr!("导入"), IconName::Download);
        let button = if compact {
            Button::icon_only(key, label, glyph)
        } else {
            Button::labeled_icon(key, label, glyph)
        };
        button
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(blocked))
            .on_click(cx.listener(move |view, _, window, cx| view.pick_local_mods(id, window, cx)))
    }

    fn mod_add_button(&self, id: ItemId, busy: bool, compact: bool, cx: &Context<Self>) -> Button {
        let (key, label, glyph) = ("add-mod", tr!("添加"), IconName::Plus);
        let button = if compact {
            Button::icon_only(key, label, glyph)
        } else {
            Button::labeled_icon(key, label, glyph)
        };
        button
            .variant(ButtonVariant::Primary)
            .track_focus(&self.detail.mods.browse_focus)
            .state(ButtonState::disabled_if(busy))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.browse_resources(ResourceKind::Mod, Some(id), window, cx)
            }))
    }

    fn mod_panel_actions(
        &self,
        instance: &Instance,
        busy: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = instance.id;
        let blocked = busy || instance.directory.is_none();
        row()
            .flex_shrink_0()
            .gap(SPACE_S2)
            .child(self.mod_import_button(id, blocked, compact, cx))
            .child(self.mod_add_button(id, busy, compact, cx))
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

    fn mod_filter_menu(&self, instance: &Instance, cx: &Context<Self>) -> AnyElement {
        let id = instance.id;
        let active = self.detail.mods.filter;
        let counts = mod_counts(instance);
        let choices = ModFilter::ALL.map(|(filter, key)| {
            let label = format!("{} {}", tr!(key), counts[filter as usize]);
            crate::design_system::Choice::new(filter, label)
        });
        crate::desktop::widgets::menu::attach_choices(
            "mod-filter-picker",
            move |open| {
                Button::icon_only("mod-filter-button", tr!("展开筛选"), IconName::Funnel)
                    .variant(ButtonVariant::Ghost)
                    .selected(open || active != ModFilter::All)
            },
            tr!("展开筛选"),
            choices,
            active,
            cx.listener(move |view, filter: &ModFilter, _, cx| view.filter_mods(id, *filter, cx)),
        )
        .into_any_element()
    }

    fn mod_pick_button(&self, compact: bool, cx: &Context<Self>) -> Button {
        let picking = self.detail.mods.picking;
        let label = if picking {
            tr!("完成多选")
        } else {
            tr!("多选")
        };
        let pick = if compact {
            Button::icon_only("pick-mods", label, IconName::ListChecks)
        } else {
            Button::labeled_icon("pick-mods", label, IconName::ListChecks)
        };
        pick.variant(if picking {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Ghost
        })
        .selected(picking)
        .on_click(cx.listener(move |view, _, _, cx| {
            if picking {
                view.clear_mod_selection(cx);
            } else {
                view.detail.mods.picking = true;
                cx.notify();
            }
        }))
    }

    fn mod_filter_bar(
        &self,
        instance: &Instance,
        panel_width: Option<f32>,
        actions: Option<AnyElement>,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.detail.mods;
        let stage = cfg!(target_os = "android") && self.appearance.staged;
        let inline = actions.is_some() || panel_width.is_some_and(|width| width >= 588.);
        let search = div().flex_1().min_w_0().child(ModSearch {
            query: state.query.clone(),
            compact,
            panel_width: panel_width.map(|width| width - if inline { 450. } else { 104. }),
            stage,
        });
        if compact {
            let bar = row()
                .gap(ui_length(SPACE_MICRO))
                .child(search)
                .child(self.mod_filter_menu(instance, cx));
            return bar.child(self.mod_pick_button(true, cx)).children(actions);
        }

        let pick = self.mod_pick_button(false, cx);
        let filters = ModFilters {
            owner: cx.weak_entity(),
            instance: instance.id,
            selected: state.filter,
            counts: mod_counts(instance),
            width: if inline {
                340.
            } else {
                panel_width.unwrap_or(340.)
            },
        };
        let bar = row().gap(SPACE_S2).child(search);
        if inline {
            bar.child(filters).child(pick).children(actions)
        } else {
            column()
                .gap(ui_length(SPACE_S1))
                .child(bar.child(pick))
                .child(filters)
        }
    }

    fn mod_batch_bar(
        &self,
        instance: &Instance,
        visible: &[&InstalledMod],
        wide: bool,
        compact: bool,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.detail.mods;
        let id = instance.id;
        let marks: Vec<_> = visible.iter().map(|item| item.id).collect();
        let chosen: Vec<_> = visible
            .iter()
            .filter(|item| state.selected.contains(&item.id))
            .collect();
        let all = !chosen.is_empty() && chosen.len() == visible.len();
        // The four actions leave room for three-digit totals only without the spaces.
        let tally = if cfg!(target_os = "android") && self.appearance.staged {
            format!("{}/{}", chosen.len(), visible.len())
        } else {
            format!("{} / {}", chosen.len(), visible.len())
        };

        row()
            .when(
                compact && cfg!(target_os = "android") && self.appearance.staged,
                |bar| bar.flex_1().min_w_0(),
            )
            .gap(ui_length(SPACE_S1))
            .h(ui_length(BUTTON_MEDIUM))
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
            .child(TEXT_LABEL.apply(div().flex_1().min_w_0().truncate().child(tally)))
            .children(ModAction::ALL.into_iter().map(|(action, key, label, _)| {
                let icon = match action {
                    ModAction::Enable => IconName::Check,
                    ModAction::Disable => IconName::CircleX,
                    ModAction::Update => IconName::RefreshCw,
                    ModAction::Remove => IconName::Trash,
                };
                let button = if compact {
                    Button::icon_only(key, tr!(label), icon)
                } else if wide {
                    Button::labeled_icon(key, tr!(label), icon)
                } else {
                    Button::new(key, tr!(label))
                };
                button
                    .padding(SPACE_S2, SPACE_S0)
                    .variant(if matches!(action, ModAction::Remove) {
                        ButtonVariant::DangerOutline
                    } else {
                        ButtonVariant::Ghost
                    })
                    .state(ButtonState::disabled_if(
                        busy || !chosen
                            .iter()
                            .any(|item| action.applies(item, &instance.mod_updates)),
                    ))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.apply_mod_action(id, ModRequest::Selection(action), window, cx)
                    }))
            }))
    }

    fn mod_cell(
        &self,
        instance: &Instance,
        item: &InstalledMod,
        directory: Option<&std::path::Path>,
        metrics: RowMetrics,
        cx: &Context<Self>,
    ) -> AnyElement {
        let state = &self.detail.mods;
        let c = palette(cx);
        let id = instance.id;
        let mod_id = item.id;
        let busy = self.instance_busy(id) || directory.is_none();
        let updates = &instance.mod_updates;
        let identified = updates.identified(item);
        let project = identified.map_or(item.record.project_id.as_str(), |info| {
            info.current.project_id.as_str()
        });
        let current = identified.map_or_else(
            || match item.record.version.as_str() {
                "" => local_release(&item.record.filename)
                    .map_or(tr!("本地文件"), |(_, v)| v)
                    .to_owned(),
                "整合包随附" => tr!("整合包随附").to_owned(),
                version => version.to_owned(),
            },
            |info| info.current.version_number.clone(),
        );
        let available = updates.available(item);
        let result = updates.results.get(&item.record.filename);
        let failure = match result {
            Some(ModCheckResult::Failed(error)) => Some(error.clone()),
            _ => None,
        };
        let status = match result {
            Some(ModCheckResult::Failed(_)) => Some(tr!("检查失败").to_owned()),
            Some(ModCheckResult::Unidentified) => Some(tr!("未识别").to_owned()),
            Some(ModCheckResult::Identified(_)) => Some(available.map_or_else(
                || tr!("暂无更新").to_owned(),
                |next| format!("→ {}", brief(next, &instance.version)),
            )),
            None => match &updates.state {
                ModCheckState::Checking(name) if name == &item.record.filename => {
                    Some(tr!("正在检查更新…").to_owned())
                }
                ModCheckState::Checking(_) => Some(tr!("等待检查").to_owned()),
                _ => None,
            },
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
        let title = display_name(item).to_owned();
        let enabled = item.enabled;
        let stage = metrics.stage;
        let with_state = |text: &str| {
            if !picking {
                return text.to_owned();
            }
            let state = if enabled {
                tr!("已启用")
            } else {
                tr!("已停用")
            };
            format!("{state} · {text}")
        };
        let filename = item.record.filename.clone();
        let mark_size = px(if stage { 32. } else { 38. });
        let mark = installed_mod_mark(directory, item, project, mark_size, cx);
        let version = brief(&current, &instance.version);
        let version_width = metrics.version_width;
        let update = available.is_some() && !picking;
        // Preserve complete release IDs and filenames even when the caption is condensed.
        let mut tooltip = format!("{title} · {current}");
        if let Some(next) = available {
            tooltip.push_str(" → ");
            tooltip.push_str(next);
        }
        tooltip.push('\n');
        tooltip.push_str(&filename);
        if let Some(note) = failure
            .as_ref()
            .or(status.as_ref().filter(|_| available.is_none()))
        {
            tooltip.push('\n');
            tooltip.push_str(note);
        }

        let details = column()
            .gap(ui_length(SPACE_MICRO))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .text_size(ui_length(if stage {
                        TEXT_LABEL.size
                    } else {
                        TEXT_ACTION.size
                    }))
                    .line_height(ui_length(if stage {
                        TEXT_COMPACT.line_height
                    } else {
                        TEXT_BODY.line_height
                    }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        let inline_status = stage || available.is_some();
        let caption = row()
            .min_w_0()
            .gap(ui_length(SPACE_S1))
            .text_size(ui_length(TEXT_CAPTION.size))
            .line_height(ui_length(TEXT_CAPTION.line_height))
            .text_color(c.text_muted)
            .when(version != tr!("本地文件"), |line| {
                line.child(div().min_w_0().truncate().child(with_state(&version)))
            })
            .children(status.as_ref().filter(|_| inline_status).map(|text| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(tone)
                    .child(text.clone())
            }))
            .when(!stage || version == tr!("本地文件"), |line| {
                line.when(version != tr!("本地文件"), |line| line.child("·"))
                    .child(div().flex_1().min_w_0().truncate().child(
                        if version == tr!("本地文件") {
                            with_state(&filename)
                        } else {
                            filename
                        },
                    ))
            });
        let details = details.child(caption);
        let note = status.filter(|_| !inline_status).map(|text| {
            TEXT_CAPTION.apply(
                div()
                    .max_w(units(version_width))
                    .truncate()
                    .text_color(tone)
                    .child(text),
            )
        });
        let label = if picking {
            tr_format!("选择 {}", item.record.name)
        } else {
            tr_format!("打开 {} 的项目页", item.record.name)
        };
        let open = Button::animated(("open-mod-project", mod_id), label, 160, move |motion| {
            row()
                .w_full()
                .min_w_0()
                .gap(ui_length(SPACE_COMPACT))
                .h(units(metrics.height - 4.))
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .top(px(motion.icon_depth) - px(2. * motion.icon_hover))
                        .opacity(if enabled { 1. } else { 0.55 })
                        .child(mark),
                )
                .child(details.when(!enabled, |text| text.text_color(c.text_muted)))
                .children(note)
        })
        .full_width()
        .focus_inside(Curve::Control)
        .state(ButtonState::disabled_if(picking && busy))
        .on_click(cx.listener(move |view, _, _, cx| {
            if picking {
                view.pick_mod(mod_id, cx);
            } else {
                view.open_mod_project(id, mod_id, cx);
            }
        }));
        let target = Target::Mod(mod_id);
        let actions = (!picking).then(|| {
            let trigger = Button::icon_only(
                ("mod-actions", mod_id),
                tr_format!("{} 的更多操作", item.record.name),
                IconName::Ellipsis,
            )
            .variant(ButtonVariant::Ghost);

            row()
                .gap_0()
                .flex_shrink_0()
                .children(update.then(|| {
                    let key = ("update-mod", mod_id);
                    let button = if stage {
                        Button::icon_only(key, tr!("更新"), IconName::ArrowUp)
                    } else {
                        Button::labeled_icon(key, tr!("更新"), IconName::ArrowUp)
                            .padding(SPACE_S2, SPACE_S0)
                    };
                    button
                        .variant(ButtonVariant::AccentGhost)
                        .state(ButtonState::disabled_if(busy))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let request = ModRequest::One(ModAction::Update, mod_id);
                            view.apply_mod_action(id, request, window, cx);
                        }))
                }))
                .children((!stage && directory.is_some()).then(|| {
                    Button::icon_only(
                        ("mod-file", mod_id),
                        super::super::management::file_label(),
                        IconName::FolderOpen,
                    )
                    .variant(ButtonVariant::Ghost)
                    .on_click(
                        cx.listener(move |view, _, window, cx| target.reveal(id, view, window, cx)),
                    )
                }))
                .child(target.overflow(id, &item.record.name, trigger, cx))
        });
        let mut lead = Some(div().flex_shrink_0().child(lead));
        let line = row()
            .w_full()
            .gap(ui_length(if stage { SPACE_MICRO } else { SPACE_TIGHT }))
            .h(units(metrics.height - 4.))
            .px(ui_length(SPACE_TIGHT))
            .relative()
            .group("installed-mod-row")
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .when_else(
                        selected && picking,
                        |fill| fill.bg(c.surface_selected),
                        |fill| {
                            fill.bg(c.surface_hover)
                                .opacity(0.)
                                .group_hover("installed-mod-row", |style| style.opacity(1.))
                        },
                    )
                    .g2(Curve::Control),
            )
            .children(if picking { lead.take() } else { None })
            .child(div().flex_1().min_w_0().child(open))
            .children(actions)
            .children(lead)
            .id(("installed-mod", mod_id))
            .role(Role::ListItem)
            .aria_description(tooltip.clone())
            .tooltip(move |window, cx| {
                Tooltip::new(tooltip.clone())
                    .max_w(ui_length(METRIC_TOOLTIP_MAX))
                    .build(window, cx)
            });

        target.wrap(id, &item.record.name, line, cx)
    }

    fn pick_mod(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let selected = &mut self.detail.mods.selected;
        if !selected.remove(&id) {
            selected.insert(id);
        }

        cx.notify();
    }

    fn can_check_mods(&self, instance: &Instance) -> bool {
        !self.instance_busy(instance.id)
            && !matches!(instance.mod_updates.state, ModCheckState::Checking(_))
            && !instance.mods.is_empty()
            && instance.directory.is_some()
            && modrinth::loader_code(instance.loader).is_some()
    }

    fn mod_panel_footer(
        &self,
        instance: &Instance,
        count: usize,
        busy: bool,
        compact: bool,
        pending_count: usize,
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
        let can_check = self.can_check_mods(instance);
        let dependencies = !busy && instance.directory.is_some();
        let button = |id: &'static str, label: &'static str, glyph, enabled: bool| {
            if compact && (!instance.mods.is_empty() || self.appearance.staged) {
                Button::icon_only(id, label, glyph)
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(!enabled))
            } else {
                check_button(id, label, glyph, !enabled, cx)
            }
        };
        let audit = button(
            "check-mod-dependencies",
            tr!("检查依赖"),
            IconName::Search,
            dependencies,
        )
        .on_click(cx.listener(move |view, _, window, cx| view.open_mod_audit(id, window, cx)));
        let scan = button(
            "check-mod-updates",
            tr!("检查更新"),
            IconName::RefreshCw,
            can_check,
        )
        .on_click(cx.listener(move |view, _, _, cx| view.check_mod_updates(id, true, cx)));
        let update_all = (pending_count > 0).then(|| {
            let key = "update-visible-mods";
            let label = tr_format!("更新 {count} 个", count = pending_count);
            let update = if compact {
                Button::icon_only(key, label, IconName::ArrowUp)
            } else {
                Button::labeled_icon(key, label, IconName::ArrowUp)
            };
            update
                .variant(ButtonVariant::AccentGhost)
                .state(ButtonState::disabled_if(!dependencies || checking))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.apply_mod_action(id, ModRequest::VisibleUpdates, window, cx);
                }))
        });
        if compact {
            return row()
                .gap(ui_length(SPACE_MICRO))
                .children(update_all)
                .child(audit)
                .when(!instance.mods.is_empty(), |line| line.child(scan));
        }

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

        if let Some((stage, _)) = self.instance_install_state(id) {
            summary = stage.to_owned();
        }
        row()
            .gap(SPACE_S2)
            .h(ui_length(BUTTON_MEDIUM))
            .child(
                TEXT_CAPTION.apply(
                    row()
                        .id("mod-check-summary")
                        .role(Role::Status)
                        .gap(SPACE_S2)
                        .flex_1()
                        .min_w_0()
                        .children(checking.then(|| loading_spinner(ICON_INLINE, cx)))
                        .child(muted(summary.clone(), cx).truncate())
                        .when(checking || failed + missing > 0, |row| {
                            row.tooltip(move |w, cx| Tooltip::new(summary.clone()).build(w, cx))
                        }),
                ),
            )
            .child(audit)
            .child(scan)
            .children(update_all)
    }
}

#[cfg(test)]
mod tests {
    use super::{Audit, Problem, brief, diagnostics::Finding, group_findings, local_release};

    #[test]
    fn local_names_only_split_at_release_numbers() {
        assert_eq!(
            local_release("river-path-2.1.4-rc.2.jar"),
            Some(("river-path", "2.1.4-rc.2"))
        );
        assert_eq!(
            local_release("竹林-1.0.2+build.5.jar"),
            Some(("竹林", "1.0.2+build.5"))
        );
        assert_eq!(local_release("river-fabric-mc1.21.1.jar"), None);
        assert_eq!(local_release("mod-2.jar"), None);
    }

    #[test]
    fn audit_groups_preserve_order_and_repair_indices() {
        let findings = [Problem::Loader, Problem::Missing, Problem::Loader]
            .into_iter()
            .map(|problem| Finding {
                file: String::new(),
                detail: String::new(),
                problem,
                repair: None,
            })
            .collect();
        let audit = Audit {
            checked: 3,
            findings,
        };
        let groups = group_findings(&audit);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0][1].0, 2);
        assert_eq!(groups[1][0].0, 1);
    }

    #[test]
    fn update_labels_drop_the_game_and_loader() {
        assert_eq!(brief("mc1.20.1-0.11.4-fabric", "1.20.1"), "0.11.4");
        assert_eq!(brief("2.5.2+mc1.20.1", "1.20.1"), "2.5.2");
        assert_eq!(brief("1.6.2-beta.1", "1.20.1"), "1.6.2-beta.1");
        assert_eq!(brief("1.20.1", "1.20.1"), "1.20.1");
    }
}
