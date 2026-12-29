//! Project details live above the workspace. Release selection remains owned by the browser.
mod content;
use super::super::install::InstallIssue;
use super::*;
use crate::design_system::FormDialog;
use crate::desktop::widgets::menu;
use bamboo_ui_widgets::settings::select_field;
pub(in crate::desktop::resources) use content::ProjectDialog;

impl ResourcesView {
    fn retry_resource_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resources.source() == ResourceSource::CurseForge {
            if let Some(id) = self.resources.curseforge.project
                && matches!(self.resources.curseforge.versions, Remote::Failed(_))
            {
                self.select_curseforge_project(id, window, cx);
            }
        } else if let Some(id) = self.resources.remote.project.clone()
            && matches!(self.resources.remote.versions, Remote::Failed(_))
        {
            self.select_modrinth_project(id, window, cx);
        }
    }
}

fn caption(id: &'static str, text: String, tone: StatusTone, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .truncate()
        .text_size(ui_length(TEXT_CAPTION.size))
        .line_height(ui_length(TEXT_CAPTION.line_height))
        .text_color(tone.color(palette(cx)))
        .child(text.clone())
        .tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
}

/// Reserve the same caption and action rows before the version request completes.
/// Data packs also need room for a labeled world picker.
fn release_height(kind: ResourceKind) -> gpui_kit::Pixels {
    let actions = TEXT_CAPTION.line_height + SPACE_S1 + BUTTON_MEDIUM;
    if kind == ResourceKind::Data {
        actions + TEXT_LABEL.line_height + SPACE_S1 * 2. + METRIC_SETTINGS_PICKER
    } else {
        actions
    }
}

fn release_placeholder(cx: &App) -> Div {
    let bar = || div().bg(palette(cx).text.opacity(0.11)).g2(Curve::Control);
    let controls = row()
        .w_full()
        .gap(ui_length(SPACE_S2))
        .child(bar().flex_1().h(ui_length(BUTTON_MEDIUM)))
        .child(
            bar()
                .w(ui_length(FOOTER_ACTION_MIN_WIDTH))
                .h(ui_length(BUTTON_MEDIUM)),
        );
    div().child(bamboo_ui_widgets::feedback::skeleton(
        "project-release-placeholder",
        "project-release-pulse",
        tr!("正在读取可用版本…"),
        column()
            .gap(ui_length(SPACE_S1))
            .child(
                row().h(ui_length(TEXT_CAPTION.line_height)).child(
                    bar()
                        .w(gpui_kit::relative(0.45))
                        .h(ui_length(METRIC_PLACEHOLDER_LINE)),
                ),
            )
            .child(controls),
        cx,
    ))
}

impl ResourcesView {
    pub(in crate::desktop::resources) fn project_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.detail.as_ref()?;
        let sheet = self.resource_sheet(cx)?;
        let (title, icon, downloads) = match &dialog.project {
            Project::Modrinth(id) => {
                let p = self
                    .resources
                    .remote
                    .project()
                    .filter(|p| &p.project_id == id)?;
                let mark = resource_mark(
                    p.icon_url.as_deref(),
                    project_icon(&p.slug),
                    BUTTON_MEDIUM,
                    cx,
                );
                (&p.title, mark, p.downloads)
            }
            Project::CurseForge(id) => {
                let p = self
                    .resources
                    .curseforge
                    .project()
                    .filter(|p| &p.id == id)?;
                (
                    &p.name,
                    resource_mark(None, None, BUTTON_MEDIUM, cx),
                    p.download_count,
                )
            }
        };
        let subtitle = [
            sheet.source.to_string(),
            sheet.author.clone(),
            downloads
                .map(|count| tr_format!("下载 {} 次", count_label(count)))
                .unwrap_or_default(),
            sheet.tags.join(" · "),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let actions = row()
            .gap_0()
            .children(dialog.project.url(self.resources.kind).map(|url| {
                Button::icon_only("project-source", tr!("打开项目页"), IconName::ArrowUpRight)
                    .variant(ButtonVariant::Ghost)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }))
            .child(
                Button::icon_only("project-close", tr!("关闭"), IconName::Close)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|view, _, window, cx| view.close_detail(window, cx))),
            );
        let form = FormDialog::new(title.clone(), &dialog.focus)
            .picker()
            .reserve_size(gpui_kit::size(LAYOUT_PROJECT_WIDTH, LAYOUT_PROJECT_HEIGHT))
            .track_scroll(&dialog.scroll)
            .subtitle(subtitle)
            .leading(Some(icon))
            .trailing(actions);
        let lines = match &sheet.releases {
            Remote::Ready(lines) => lines.as_slice(),
            _ => &[],
        };
        let current = sheet
            .picked
            .as_ref()
            .and_then(|p| lines.iter().position(|l| l.id == p.id));
        let footer = match (&sheet.releases, &sheet.picked, current) {
            (_, Some(picked), Some(i)) => self.release_footer(dialog, picked, &lines[i], lines, cx),
            (Remote::Failed(error), _, _) => row()
                .child(div().flex_1().min_w_0().child(caption(
                    "release-error",
                    error.clone(),
                    StatusTone::Danger,
                    cx,
                )))
                .child(Button::new("retry-release", tr!("重试")).on_click(
                    cx.listener(|view, _, window, cx| view.retry_resource_versions(window, cx)),
                )),
            (Remote::Ready(_), _, _) => muted(
                tr_format!(
                    "这个{label}没有匹配当前筛选的可安装版本。",
                    label = self.resources.kind.label()
                ),
                cx,
            ),
            _ => release_placeholder(cx),
        };
        let footer = column()
            .min_h(ui_length(release_height(self.resources.kind)))
            .justify_end()
            .child(footer);
        let mut form = form.footer(footer);
        let content = dialog.article(cx);
        #[cfg(target_os = "android")]
        let notes = if self.resources.kind == ResourceKind::Pack {
            use crate::minecraft::diagnostics::android_pack;

            match dialog.project {
                Project::Modrinth(_) => self
                    .picked_modrinth_version()
                    .map(|v| android_pack::preview(v.required_filenames())),
                Project::CurseForge(_) => self
                    .curseforge_release()
                    .map(|file| android_pack::preview([file.filename.as_str()])),
            }
        } else {
            None
        };
        #[cfg(not(target_os = "android"))]
        let notes: Option<Vec<String>> = None;
        let content = if let Some(notes) = notes {
            column()
                .gap(ui_length(SPACE_S2))
                .children(notes.into_iter().map(|note| {
                    TEXT_LABEL.apply(div().text_color(palette(cx).warning).child(note))
                }))
                .child(if dialog.article_pending() {
                    FormDialog::loading_row("project-article", tr!("正在加载…"), cx)
                } else {
                    content
                })
        } else {
            form = form.loading(dialog.article_pending().then_some(tr!("正在加载…")));
            content
        };
        let owner = cx.weak_entity();
        Some(
            form.render(
                content,
                move |window, cx| {
                    let _ = owner.update(cx, |view, cx| view.close_detail(window, cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }

    fn release_footer(
        &self,
        dialog: &ProjectDialog,
        picked: &Picked,
        line: &Line,
        lines: &[Line],
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.resources;
        let issue = picked.issue.as_ref();
        let installed = matches!(issue, Some(InstallIssue::ProjectInstalled));
        let job = picked.job.or_else(|| {
            matches!(issue, Some(InstallIssue::Busy))
                .then(|| state.target_id(cx))
                .flatten()
        });
        let feedback = job.and_then(|id| self.download_feedback(id).map(|f| (id, f)));
        let mut meta = vec![picked.compatibility.clone(), day(line.date)];
        if let Some(size) = picked.size {
            meta.push(bamboo_ui_storage::size(size));
        }
        let download = state.kind == ResourceKind::Data && state.world_id(cx).is_none();
        if state.kind == ResourceKind::Pack {
            meta.insert(0, tr!("将创建新实例，可选文件默认跳过。").into());
        } else if state.kind == ResourceKind::Mod
            && (self
                .picked_modrinth_version()
                .is_some_and(|v| v.required_count() > 0)
                || self
                    .curseforge_release()
                    .is_some_and(|v| v.has_required_dependencies()))
        {
            meta.insert(0, tr!("安装时同时解析并下载必需依赖。").into());
        } else if let Some(shader) = &picked.shader {
            meta.insert(0, tr_format!("所需光影加载器 - {}", shader));
            if let Some(hint) = picked.hint {
                meta.insert(1, hint.into());
            }
        } else if download {
            meta.insert(
                0,
                tr!("保存到实例的 datapacks 文件夹，可在游戏中手动导入。").into(),
            );
        }
        let (message, tone, button) = if let Some((id, (text, tone, fraction))) = feedback {
            let label = if matches!(tone, StatusTone::Danger) {
                tr!("查看错误")
            } else {
                tr!("查看进度")
            };
            let text = fraction
                .map(|f| format!("{text} - {:.0}%", f * 100.))
                .unwrap_or(text);
            let button = Button::new("project-progress", label).on_click(cx.listener(
                move |view, _, window, cx| {
                    view.close_detail(window, cx);
                    cx.emit(ResourcesEvent::OpenDownload(id));
                },
            ));
            (text, tone, button)
        } else {
            let label = match (installed, download, state.kind) {
                (true, true, _) => tr!("已下载"),
                (true, false, _) => tr!("已安装"),
                (false, true, _) => tr!("下载到实例"),
                (_, _, ResourceKind::World) => tr!("导入"),
                _ => tr!("确认安装"),
            };
            let (message, tone) = match issue {
                Some(InstallIssue::ProjectInstalled) if download => {
                    (meta.join(" · "), StatusTone::Success)
                }
                Some(i) if installed => (i.message(), StatusTone::Success),
                Some(i) => (i.message(), StatusTone::Warning),
                None => (meta.join(" · "), StatusTone::Neutral),
            };
            let release = picked.id.clone();
            let button = Button::new("project-install", label)
                .state(ButtonState::disabled_if(issue.is_some() || !line.usable))
                .on_click(cx.listener(move |view, _, window, cx| {
                    let Some(d) = &view.detail else { return };
                    if view.resources.release.as_ref() != Some(&release) {
                        return;
                    }
                    match &d.project {
                        Project::Modrinth(id) if view.can_install_modrinth(id, cx) => {
                            view.install_modrinth_selection(cx)
                        }
                        Project::CurseForge(id) if view.can_install_curseforge(*id, cx) => {
                            view.install_curseforge_selection(cx)
                        }
                        _ => return,
                    }
                    view.close_detail(window, cx);
                }));
            (message, tone, button)
        };
        let choices = dialog
            .choices
            .get_or_init(|| {
                lines
                    .iter()
                    .filter(|line| line.usable)
                    .map(|line| {
                        let tag = line
                            .channel
                            .map(|tag| format!(" · {tag}"))
                            .unwrap_or_default();
                        let games = span(file_games(line.games));
                        let label = format!("{}{tag} · {} · {games}", line.name, day(line.date));
                        Choice::new(line.id.to_string(), label)
                    })
                    .collect()
            })
            .clone();
        let label = line.name.to_owned();
        let project = dialog.project.clone();
        let change = menu::attach_choices(
            "resource-release",
            move |open| {
                let arrow = if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                };
                let version = row()
                    .w_full()
                    .child(TEXT_BODY.label(div().flex_1().min_w_0().truncate(), label.clone()))
                    .child(crate::design_system::inline_icon(arrow));
                Button::with_content("project-version", label, version).full_width()
            },
            tr!("版本"),
            choices,
            picked.id.clone(),
            cx.listener(move |view, id: &String, _, cx| {
                if view.detail.as_ref().is_some_and(|d| d.project == project) {
                    view.resources.release = Some(id.clone());
                    cx.notify();
                }
            }),
        );
        column()
            .gap(ui_length(SPACE_S1))
            .when(state.kind == ResourceKind::Data, |el| {
                el.child(select_field(
                    "resource-world",
                    tr!("目标存档"),
                    tr!("选择存档"),
                    &state.world,
                    cx,
                ))
            })
            .child(caption("project-info", message, tone, cx))
            .child(
                row()
                    .gap(ui_length(SPACE_S2))
                    .child(div().flex_1().min_w_0().child(change))
                    .child(
                        button
                            .min_width(FOOTER_ACTION_MIN_WIDTH)
                            .variant(ButtonVariant::Primary),
                    ),
            )
    }
}
