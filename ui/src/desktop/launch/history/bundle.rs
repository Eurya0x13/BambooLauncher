use super::*;
use crate::design_system::labeled_checkbox;
use diagnostics::bundle::{Part, Section, export};

pub(super) struct PreviewPage {
    request: Uuid,
    sections: Option<Result<Arc<Vec<Section>>, String>>,
    selected: Vec<Part>,
    active: Part,
    scroll: ScrollHandle,
}

fn prepare(path: &Path, id: Uuid, names: &[String], game: String) -> io::Result<Vec<Section>> {
    let (dir, report) = checked_record(path, id)?;
    let environment = format!(
        "Bamboo Launcher {}\n{} {}\n{}\nJava: {}\n{}\n{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        game,
        report.java,
        report.graphics.join("\n"),
        report.graphics_runtime.join("\n")
    );
    let mut checks = vec![report.outcome.display().0.to_owned()];

    for check in report.checks {
        checks.push(format!(
            "{} - {}\n{}",
            check.name,
            check.state.display().0,
            check.detail
        ));
    }

    checks.extend(report.warnings);
    checks.extend(report.error);
    let mut sections = vec![
        Section::redact(Part::Environment, &environment, names),
        Section::redact(Part::Checks, &checks.join("\n"), names),
    ];

    for (part, file) in [
        (Part::Launcher, OUTPUT_LOG),
        (Part::Game, GAME_LOG),
        (Part::Crash, CRASH),
    ] {
        let path = dir.join(file);
        if stamp(&path).is_none() {
            continue;
        }

        let input = if part == Part::Crash {
            read_excerpt(&path, PREVIEW_BYTES, true)?
        } else {
            read_tail(&path)?
        };

        sections.push(Section::redact(part, &input, names));
    }

    Ok(sections)
}

fn label(kind: Part) -> &'static str {
    match kind {
        Part::Environment => tr!("环境信息"),
        Part::Checks => tr!("启动检查"),
        Part::Launcher => tr!("启动输出"),
        Part::Game => tr!("游戏日志"),
        Part::Crash => tr!("崩溃报告"),
    }
}

impl AppShell {
    pub(super) fn prepare_bundle(&mut self, instance: ItemId, id: Uuid, cx: &mut Context<Self>) {
        let Some(item) = self.library.instance(instance) else {
            return;
        };

        let Some(path) = item.directory.clone() else {
            return;
        };

        let game = format!("Minecraft {} - {}", item.version, item.loader.label());
        let names = self
            .library
            .accounts
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>();
        let request = Uuid::new_v4();

        self.detail.logs.bundle = Some(PreviewPage {
            request,
            sections: None,
            active: Part::Environment,
            scroll: ScrollHandle::new(),
            selected: Vec::new(),
        });
        reset_scroll(&self.detail.scroll);
        cx.notify();
        let read = cx.background_executor().spawn(async move {
            prepare(&path, id, &names, game)
                .map(Arc::new)
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                let Some(page) = view
                    .detail
                    .logs
                    .bundle
                    .as_mut()
                    .filter(|p| p.request == request)
                else {
                    return;
                };

                if let Ok(parts) = &result {
                    page.selected = parts.iter().map(Section::part).collect();
                }

                page.sections = Some(result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn bundle_page(&self, page: &PreviewPage, cx: &Context<Self>) -> Div {
        let panel = if self.appearance.staged {
            column()
        } else {
            self.workspace_panel(cx)
        }
        .gap(SPACE_S3)
        .min_w_0();
        let sections = match &page.sections {
            None => return panel.child(loading_indicator("bundle-load", tr!("正在脱敏"), cx)),
            Some(Err(e)) => return panel.child(status(e.clone(), StatusTone::Danger, cx)),
            Some(Ok(data)) => data.clone(),
        };
        let selected = page.selected.clone();
        let busy = self.archive_exporting;
        let surface = self.appearance.workspace_surface(cx);
        let options = row()
            .flex_wrap()
            .gap(SPACE_S3)
            .children(sections.iter().map(|section| {
                let kind = section.part();

                labeled_checkbox(
                    kind.filename(),
                    label(kind),
                    selected.contains(&kind),
                    busy,
                    cx.listener(move |view, value, _, cx| {
                        let Some(page) = &mut view.detail.logs.bundle else {
                            return;
                        };

                        reset_scroll(&page.scroll);
                        page.selected.retain(|k| *k != kind);

                        if *value {
                            page.selected.push(kind);
                            page.active = kind;
                        } else if page.active == kind
                            && let Some(first) = page.selected.first()
                        {
                            page.active = *first;
                        }

                        cx.notify();
                    }),
                )
            }));
        let tabs = if cfg!(target_os = "android") {
            row().flex_wrap().gap(SPACE_S2)
        } else {
            source_strip(cx)
        }
        .children(
            sections
                .iter()
                .filter(|s| selected.contains(&s.part()))
                .map(|section| {
                    let kind = section.part();

                    Button::new(("preview-section", kind as usize), label(kind))
                        .tile()
                        .size(LOG_ACTION)
                        .map(|button| {
                            if cfg!(target_os = "android") {
                                button
                                    .variant(ButtonVariant::Outline)
                                    .selected_on_panel(page.active == kind, surface)
                            } else {
                                button
                                    .variant(ButtonVariant::Ghost)
                                    .selected_row(page.active == kind)
                            }
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(page) = &mut view.detail.logs.bundle {
                                reset_scroll(&page.scroll);
                                page.active = kind;
                                cx.notify();
                            }
                        }))
                }),
        );
        let active = sections
            .iter()
            .find(|s| s.part() == page.active && selected.contains(&s.part()))
            .map(|s| s.text().to_owned());

        let save = Button::new(
            "save-diagnostic-zip",
            if busy {
                tr!("正在导出")
            } else {
                tr!("导出 ZIP")
            },
        )
        .tile()
        .when(!cfg!(target_os = "android"), |button| {
            button.variant(ButtonVariant::Primary)
        })
        .state(ButtonState::disabled_if(selected.is_empty() || busy))
        .on_click(cx.listener(move |view, _, window, cx| {
            let sections = sections.clone();
            let selected = selected.clone();
            view.export_archive(window, cx, move |folder| {
                export(folder, &sections, &selected)
            });
        }));
        let hint = tr!(
            "日志取末尾，崩溃报告取开头，各最多 32 KiB。已过滤常见敏感信息，分享前请逐项核对。"
        );
        let actions = if cfg!(target_os = "android") {
            row()
                .justify_between()
                .flex_wrap()
                .gap(SPACE_S2)
                .child(options)
                .child(save)
        } else {
            options.child(div().ml_auto().child(save))
        };
        panel
            .child(muted(hint, cx))
            .child(actions)
            .when(active.is_some() || cfg!(target_os = "android"), |panel| {
                panel.child(tabs)
            })
            .child(match active {
                Some(text) => self
                    .log_viewport("bundle-log-preview", &page.scroll, text, cx)
                    .h(BUTTON_LIST_ROW * 5.),
                None => muted(tr!("请选择要导出的内容"), cx),
            })
    }
}
