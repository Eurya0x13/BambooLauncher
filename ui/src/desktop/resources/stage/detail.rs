//! Project details live above the workspace. Release selection remains owned by the browser.
mod content;
mod version;
use super::super::install::InstallIssue;
use super::*;
use crate::design_system::{
    Divider, FormBody, FormDialog, content::text::InlineText, selection_amount, status,
};
use bamboo_ui_widgets::settings::Select;
pub(in crate::desktop::resources) use content::ProjectDialog;

impl ResourcesView {
    fn retry_resource_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .detail
            .as_ref()
            .is_some_and(ProjectDialog::article_failed)
        {
            self.load_description(cx);
        }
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

fn caption(id: &'static str, content: InlineText, tone: StatusTone, cx: &App) -> impl IntoElement {
    let text = content.plain_text();
    div()
        .id(id)
        .truncate()
        .text_size(ui_length(TEXT_CAPTION.size))
        .line_height(ui_length(TEXT_CAPTION.line_height))
        .text_color(tone.color(palette(cx)))
        .child(content)
        .tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
}

/// Keep room for the actual actions, including the destination only if there is a choice.
#[derive(Clone, Copy)]
enum ReleaseLayout {
    Basic,
    InlineWorld,
    StackedWorld,
}

impl ReleaseLayout {
    fn new(world: bool, available: gpui_kit::Pixels, rem: gpui_kit::Pixels) -> Self {
        let width = METRIC_SETTINGS_CHOICE_MIN
            + METRIC_WORLD_PICKER
            + METRIC_TOOLBAR_ACTION
            + METRIC_PLACEHOLDER_VALUE
            + SPACE_S3 * 3.;
        if !world {
            Self::Basic
        } else if available >= ui_length(width).to_pixels(rem) {
            Self::InlineWorld
        } else {
            Self::StackedWorld
        }
    }

    fn height(self) -> gpui_kit::Pixels {
        let version = TEXT_ACTION.line_height + SPACE_S1 + TEXT_CAPTION.line_height;
        if matches!(self, Self::StackedWorld) {
            version + METRIC_SETTINGS_PICKER + SPACE_S2
        } else {
            version
        }
    }

    fn initial_height(self) -> gpui_kit::Pixels {
        // Mirror the action area above the loading indicator. This is the minimum;
        // the measured article can expand the dialog up to the shared height limit.
        let edge = SPACE_S4 + SPACE_S3 * 2. + STROKE_DIVIDER + self.height();
        edge * 2. + ICON_LARGE + SPACE_S2
    }

    fn placeholder(self, cx: &App) -> Div {
        let bar = || div().bg(palette(cx).text.opacity(0.16)).g2(Curve::Control);
        let line = |height, width| {
            row().h(ui_length(height)).child(
                bar()
                    .w(gpui_kit::relative(width))
                    .h(ui_length(METRIC_PLACEHOLDER_LINE)),
            )
        };
        let version = column()
            .flex_1()
            .gap(ui_length(SPACE_S1))
            .child(line(TEXT_ACTION.line_height, 0.32))
            .child(line(TEXT_CAPTION.line_height, 0.68));
        let target = row()
            .justify_between()
            .child(
                bar()
                    .w(ui_length(METRIC_PLACEHOLDER_VALUE))
                    .h(ui_length(METRIC_PLACEHOLDER_LINE)),
            )
            .child(
                bar()
                    .w(ui_length(METRIC_WORLD_PICKER))
                    .max_w_full()
                    .h(ui_length(METRIC_SETTINGS_PICKER)),
            );
        let action = bar()
            .w(ui_length(FOOTER_ACTION_MIN_WIDTH))
            .h(ui_length(BUTTON_MEDIUM));
        let slots = self.arrange(version, target, action);
        div().child(bamboo_ui_widgets::feedback::skeleton(
            "project-release-placeholder",
            "project-release-pulse",
            tr!("正在读取可用版本…"),
            slots,
            cx,
        ))
    }

    fn arrange(self, version: Div, target: Div, action: impl IntoElement) -> Div {
        let actions = row().w_full().child(version);
        match self {
            Self::Basic => actions.child(action),
            Self::InlineWorld => actions.child(target.flex_none()).child(action),
            Self::StackedWorld => column()
                .gap(ui_length(SPACE_S2))
                .child(target)
                .child(actions.child(action)),
        }
    }
}

impl ResourcesView {
    pub(in crate::desktop::resources) fn project_dialog(
        &self,
        window: &mut Window,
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
        let mut images = dialog.images.loaded().into_iter();
        let preview = images.next().map(|image| {
            bamboo_ui_widgets::lightbox::Lightbox::new("project-images", image, tr!("查看图片"))
                .additional_images(images)
        });
        let actions = row()
            .gap_0()
            .children(preview)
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
        let mut form = FormDialog::new(title.clone(), &dialog.focus)
            .picker()
            .reserve_size(gpui_kit::size(LAYOUT_PROJECT_WIDTH, LAYOUT_PROJECT_HEIGHT))
            .track_scroll(&dialog.scroll)
            .subtitle(subtitle)
            .leading(Some(icon))
            .trailing(actions);
        if dialog.closing {
            let owner = cx.weak_entity();
            let focus = dialog.focus.clone();
            form = form.closing(move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view
                        .detail
                        .as_ref()
                        .is_some_and(|d| d.closing && d.focus == focus)
                    {
                        view.finish_detail(window, cx);
                    }
                });
            });
        }
        let layout = ReleaseLayout::new(
            self.resources.kind == ResourceKind::Data
                && self.resources.world.read(cx).choices().len() > 1,
            form.content_width(window),
            window.rem_size(),
        );
        let form = form.fit_height(layout.initial_height());
        let lines = match &sheet.releases {
            Remote::Ready(lines) => lines.as_slice(),
            _ => &[],
        };
        let current = sheet
            .picked
            .as_ref()
            .and_then(|p| lines.iter().position(|l| l.id == p.id));
        let footer = match (&sheet.releases, &sheet.picked, current) {
            (_, Some(picked), Some(i)) => {
                self.release_footer(dialog, picked, &lines[i], lines, title, layout, cx)
            }
            (Remote::Failed(error), _, _) => row()
                .child(div().flex_1().min_w_0().child(caption(
                    "release-error",
                    InlineText::new("error").fixed(error.clone()),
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
            _ => layout.placeholder(cx),
        };
        let ready = !sheet.releases.pending();
        let blend = selection_amount("project-release-ready".into(), ready, window, cx);
        // Let the controls own layout from their first frame. Keep the same skeleton
        // underneath until they are opaque, so the slot never flashes empty.
        let footer = column()
            .relative()
            .min_h(ui_length(layout.height()))
            .justify_center()
            .when(ready && blend < 1., |slot| {
                slot.child(
                    layout
                        .placeholder(cx)
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .opacity(1. - blend),
                )
            })
            .child(footer.when(ready, |content| content.opacity(blend)));
        let form = form.footer(column().child(Divider::Inline).child(footer));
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
        let versions_failed = matches!(sheet.releases, Remote::Failed(_));
        let content = if let Some(notes) = notes {
            column()
                .gap(ui_length(SPACE_S2))
                .children(notes.into_iter().map(|note| {
                    TEXT_LABEL.apply(div().text_color(palette(cx).warning).child(note))
                }))
                .child(if dialog.article_pending() {
                    FormDialog::loading_row("project-article", tr!("正在加载…"), cx)
                } else {
                    dialog.article(title, versions_failed, cx)
                })
                .into()
        } else if dialog.article_pending() {
            FormBody::Loading(tr!("正在加载…"))
        } else {
            FormBody::Content(FormDialog::reveal(
                "project-article-ready",
                dialog.article(title, versions_failed, cx),
                cx,
            ))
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
        title: &str,
        layout: ReleaseLayout,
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
        }
        let (message, tone, action) = if let Some((id, (text, tone, percent))) = feedback {
            let label = if matches!(tone, StatusTone::Danger) {
                tr!("查看错误")
            } else {
                tr!("查看进度")
            };
            let mut text = InlineText::new(("project-transfer", id)).field("phase", text);
            if let Some(n) = percent {
                text = text
                    .fixed(" - ")
                    .number("progress", n.to_string(), u64::from(n))
                    .fixed("%");
            }
            let button = Button::new("project-progress", label).on_click(cx.listener(
                move |view, _, window, cx| {
                    view.finish_detail(window, cx);
                    cx.emit(ResourcesEvent::OpenDownload(id));
                },
            ));
            (
                text,
                tone,
                button.variant(ButtonVariant::Primary).into_any_element(),
            )
        } else if installed {
            let label = if download {
                tr!("已下载")
            } else {
                tr!("已安装")
            };
            let check = status(label, StatusTone::Success, cx)
                .flex_none()
                .into_any_element();
            (
                InlineText::new("installed-meta").fixed(meta.join(" · ")),
                StatusTone::Neutral,
                check,
            )
        } else {
            let label = if download {
                tr!("下载到实例")
            } else if state.kind == ResourceKind::World {
                tr!("导入")
            } else {
                tr!("确认安装")
            };
            let (message, tone) = match issue {
                Some(i) => (i.message(), StatusTone::Warning),
                None => (meta.join(" · "), StatusTone::Neutral),
            };
            let release = picked.id.clone();
            let button = Button::new("project-install", label)
                .state(ButtonState::disabled_if(issue.is_some() || !line.usable))
                .on_click(cx.listener(move |view, _, window, cx| {
                    let Some(d) = &view.detail else { return };
                    if d.closing || view.resources.release.as_ref() != Some(&release) {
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
                    view.finish_detail(window, cx);
                }));
            let button = button
                .min_width(FOOTER_ACTION_MIN_WIDTH)
                .variant(ButtonVariant::Primary);
            (
                InlineText::new("release-meta").fixed(message),
                tone,
                button.into_any_element(),
            )
        };
        let version = column()
            .flex_1()
            .gap(ui_length(SPACE_S1))
            .child(version::version_control(
                dialog, picked, line, lines, title, cx,
            ))
            .child(caption("project-info", message, tone, cx));
        let action = div()
            .id("project-data-location")
            .flex_none()
            .when(download, |el| {
                el.tooltip(|window, cx| {
                    Tooltip::new(tr!("保存到实例的 datapacks 文件夹，可在游戏中手动导入。"))
                        .build(window, cx)
                })
            })
            .child(action);
        let target = if matches!(layout, ReleaseLayout::Basic) {
            div()
        } else {
            let control = Select::control(
                "resource-world",
                tr!("目标存档"),
                tr!("选择存档"),
                &state.world,
                cx,
            );
            row()
                .justify_between()
                .child(
                    TEXT_LABEL
                        .label(div().flex_none(), tr!("目标存档"))
                        .text_color(palette(cx).text_muted),
                )
                .child(
                    div()
                        .w(ui_length(METRIC_WORLD_PICKER))
                        .min_w_0()
                        .child(control),
                )
        };
        layout.arrange(version, target, action)
    }
}
