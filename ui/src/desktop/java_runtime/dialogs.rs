use std::path::PathBuf;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, Focusable as _, IntoElement,
    ParentElement as _, PathPromptOptions, Styled as _, Task, Window, div,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, ControlSize, FormDialog, IconName, InputEvent,
        InputState, SelectEvent, SelectFieldState, StatusTone, loading_indicator, new_select,
        select_field, status, text_field, tokens::*,
    },
    minecraft::java::{self, Distribution, Release},
};

use super::{AppShell, column, muted, row};

pub(super) struct PathDialog {
    focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    input: Entity<InputState>,
    saving: Option<Task<()>>,
    error: Option<String>,
}

pub(super) struct DownloadDialog {
    focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    vendor: Entity<SelectFieldState<Option<Distribution>>>,
    major: Entity<SelectFieldState<Option<u8>>>,
    version: Entity<SelectFieldState<Option<String>>>,
    selection: Option<Distribution>,
    catalog_key: Option<(Distribution, u8)>,
    catalog: Vec<Release>,
    query: Option<Task<()>>,
    error: Option<String>,
}

impl DownloadDialog {
    fn selected(&self, cx: &Context<AppShell>) -> Option<&Release> {
        let version = self.version.read(cx).selected_value()?.as_deref()?;

        self.catalog
            .iter()
            .find(|release| release.version == version)
    }
}

impl AppShell {
    pub(super) fn open_java_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let return_focus = window.focused(cx);
        let focus = cx.focus_handle().tab_stop(false);
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if cfg!(windows) {
                r"C:\Java\jdk-21\bin\java.exe"
            } else {
                "/opt/jdk-21/bin/java"
            })
        });

        cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
            InputEvent::Change => {
                if let Some(dialog) = &mut view.java_settings.path_dialog {
                    dialog.error = None;
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => view.submit_java_path(window, cx),
            _ => {}
        })
        .detach();
        input.focus_handle(cx).focus(window, cx);
        self.java_settings.path_dialog = Some(PathDialog {
            focus,
            return_focus,
            input,
            saving: None,
            error: None,
        });
        cx.notify();
    }

    fn browse_java_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.java_settings.path_dialog else {
            return;
        };

        let identity = dialog.focus.clone();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择 Java 可执行文件").into()),
        });

        cx.spawn_in(window, async move |view, cx| {
            let result = selection.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(dialog) = view
                    .java_settings
                    .path_dialog
                    .as_mut()
                    .filter(|dialog| dialog.focus == identity)
                else {
                    return;
                };

                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first().and_then(|path| path.to_str()) {
                            dialog
                                .input
                                .update(cx, |input, cx| input.set_value(path, window, cx));
                        } else {
                            dialog.error = Some(tr!("无法读取该文件路径。").into());
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => dialog.error = Some(tr!("未能打开文件选择器。").into()),
                }

                dialog.input.focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_java_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self
            .java_settings
            .path_dialog
            .as_mut()
            .filter(|dialog| dialog.saving.is_none())
        else {
            return;
        };

        let input = dialog.input.read(cx).value();
        let path = PathBuf::from(input.trim());

        if !path.is_absolute() {
            dialog.error = Some(tr!("请输入 Java 可执行文件的绝对路径。").into());
            dialog.input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }

        let identity = dialog.focus.clone();
        dialog.error = None;
        let request = cx
            .background_executor()
            .spawn(async move { java::add_custom(&path) });
        dialog.saving = Some(cx.spawn_in(window, async move |view, cx| {
            let result = request.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(dialog) = view
                    .java_settings
                    .path_dialog
                    .as_mut()
                    .filter(|dialog| dialog.focus == identity)
                else {
                    return;
                };

                dialog.saving = None;

                match result {
                    Ok(()) => {
                        view.close_java_path(window, cx);
                        view.refresh_java(window, cx);
                        view.notify_success(tr!("已添加 Java 路径"), cx);
                    }
                    Err(error) => {
                        dialog.error = Some(format!("{error:#}"));
                        dialog.input.focus_handle(cx).focus(window, cx);
                    }
                }

                cx.notify();
            });
        }));
        cx.notify();
    }

    fn close_java_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .java_settings
            .path_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.saving.is_some())
        {
            return;
        }

        if let Some(dialog) = self.java_settings.path_dialog.take() {
            if let Some(focus) = dialog.return_focus {
                focus.focus(window, cx);
            }

            cx.notify();
        }
    }

    pub(super) fn open_jre_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vendor = new_select(
            Distribution::ALL
                .into_iter()
                .map(|vendor| Choice::new(Some(vendor), vendor.label()))
                .collect(),
            None,
            window,
            cx,
        );
        let major = new_select(Vec::new(), None, window, cx);
        let version = new_select(Vec::new(), None, window, cx);

        cx.subscribe_in(&vendor, window, |view, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(Some(vendor))) = event {
                view.select_jre_vendor(*vendor, window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&major, window, |view, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(Some(major))) = event
                && let Some(vendor) = view
                    .java_settings
                    .download_dialog
                    .as_ref()
                    .and_then(|dialog| dialog.selection)
            {
                view.load_jre_releases(vendor, *major, window, cx);
            }
        })
        .detach();
        cx.subscribe(&version, |_, _, _: &SelectEvent<_>, cx| cx.notify())
            .detach();
        let return_focus = window.focused(cx);
        vendor.focus_handle(cx).focus(window, cx);
        self.java_settings.download_dialog = Some(DownloadDialog {
            focus: cx.focus_handle().tab_stop(false),
            return_focus,
            vendor,
            major,
            version,
            selection: None,
            catalog_key: None,
            catalog: Vec::new(),
            query: None,
            error: None,
        });
        cx.notify();
    }

    fn select_jre_vendor(
        &mut self,
        vendor: Distribution,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self
            .java_settings
            .download_dialog
            .as_mut()
            .filter(|dialog| dialog.selection != Some(vendor))
        else {
            return;
        };

        dialog.selection = Some(vendor);
        dialog.catalog_key = None;
        dialog.query = None;
        dialog.error = None;
        dialog.catalog.clear();
        dialog
            .version
            .update(cx, |field, cx| field.set_items(Vec::new(), window, cx));
        dialog.major.update(cx, |field, cx| {
            field.set_items(
                vendor
                    .majors()
                    .iter()
                    .map(|&major| Choice::new(Some(major), format!("Java {major}")))
                    .collect(),
                window,
                cx,
            );
            field.set_selected_index(None, window, cx);
        });
        cx.notify();
    }

    fn load_jre_releases(
        &mut self,
        vendor: Distribution,
        major: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.java_settings.download_dialog else {
            return;
        };

        let identity = dialog.focus.clone();
        dialog.catalog_key = Some((vendor, major));
        dialog.error = None;
        dialog.catalog.clear();
        dialog
            .version
            .update(cx, |field, cx| field.set_items(Vec::new(), window, cx));
        let request = cx
            .background_executor()
            .spawn(async move { java::releases(vendor, major) });
        dialog.query = Some(cx.spawn_in(window, async move |view, cx| {
            let result = request.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(dialog) = view
                    .java_settings
                    .download_dialog
                    .as_mut()
                    .filter(|dialog| {
                        dialog.focus == identity && dialog.catalog_key == Some((vendor, major))
                    })
                else {
                    return;
                };

                dialog.query = None;

                match result {
                    Ok(catalog) => {
                        dialog.version.update(cx, |field, cx| {
                            field.set_items(
                                catalog
                                    .iter()
                                    .map(|release| {
                                        Choice::new(
                                            Some(release.version.clone()),
                                            release.version.clone(),
                                        )
                                    })
                                    .collect(),
                                window,
                                cx,
                            );
                        });
                        dialog.catalog = catalog;
                    }
                    Err(error) => dialog.error = Some(format!("{error:#}")),
                }

                cx.notify();
            });
        }));
        cx.notify();
    }

    fn close_jre_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.java_settings.download_dialog.take() {
            if let Some(focus) = dialog.return_focus {
                focus.focus(window, cx);
            }

            cx.notify();
        }
    }

    fn submit_jre_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(release) = self
            .java_settings
            .download_dialog
            .as_ref()
            .and_then(|dialog| dialog.selected(cx))
            .cloned()
        else {
            return;
        };

        if self
            .java_settings
            .runtimes
            .iter()
            .any(|entry| entry.matches_release(&release))
        {
            return;
        }

        self.close_jre_picker(window, cx);
        self.install_java(release, window, cx);
    }

    pub(in crate::desktop) fn java_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let owner = cx.weak_entity();
        if let Some(dialog) = &self.java_settings.path_dialog {
            let saving = dialog.saving.is_some();
            let body = column()
                .gap(SPACE_S4)
                .child(TEXT_CAPTION.apply(muted(tr!("填写 java 或 java.exe 的绝对路径。"), cx)))
                .child(text_field(
                    "java-path-input",
                    tr!("Java 可执行文件"),
                    &dialog.input,
                    None,
                    cx,
                ))
                .children(
                    dialog
                        .error
                        .as_ref()
                        .map(|error| status(error.clone(), StatusTone::Danger, cx)),
                )
                .child(
                    row()
                        .justify_between()
                        .child(
                            Button::labeled_icon(
                                "browse-java-path",
                                tr!("选择文件"),
                                IconName::FolderOpen,
                            )
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .size(ControlSize::Small)
                            .state(ButtonState::disabled_if(saving))
                            .on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.browse_java_path(window, cx)
                                }),
                            ),
                        )
                        .child(
                            row()
                                .gap(SPACE_S2)
                                .child(
                                    Button::new("cancel-java-path", tr!("取消"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .state(ButtonState::disabled_if(saving))
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.close_java_path(window, cx)
                                        })),
                                )
                                .child(
                                    Button::new(
                                        "submit-java-path",
                                        if saving {
                                            tr!("正在验证…")
                                        } else {
                                            tr!("添加路径")
                                        },
                                    )
                                    .tile()
                                    .variant(ButtonVariant::Primary)
                                    .state(if saving {
                                        ButtonState::Loading
                                    } else {
                                        ButtonState::Ready
                                    })
                                    .on_click(cx.listener(
                                        |view, _, window, cx| view.submit_java_path(window, cx),
                                    )),
                                ),
                        ),
                );
            return Some(
                FormDialog::new(tr!("添加自定义路径"), &dialog.focus)
                    .render(
                        body,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| view.close_java_path(window, cx));
                        },
                        window,
                        cx,
                    )
                    .into_any_element(),
            );
        }

        let dialog = self.java_settings.download_dialog.as_ref()?;
        let release = dialog.selected(cx);
        let installed = release.is_some_and(|release| {
            self.java_settings
                .runtimes
                .iter()
                .any(|entry| entry.matches_release(release))
        });
        let queued = release
            .and_then(|release| self.java_download(release))
            .is_some();
        let body =
            column()
                .gap(SPACE_S4)
                .child(select_field(
                    "jre-vendor",
                    tr!("发行版"),
                    tr!("选择发行版"),
                    &dialog.vendor,
                    cx,
                ))
                .children(dialog.selection.map(|_| {
                    select_field(
                        "jre-major",
                        tr!("Java 主版本"),
                        tr!("选择 Java 主版本"),
                        &dialog.major,
                        cx,
                    )
                }))
                .children(dialog.query.is_some().then(|| {
                    loading_indicator("loading-jre-catalog", tr!("正在读取 JRE 版本…"), cx)
                }))
                .children(dialog.error.as_ref().zip(dialog.catalog_key).map(
                    |(error, (vendor, major))| {
                        column()
                            .gap(SPACE_S2)
                            .child(status(error.clone(), StatusTone::Danger, cx))
                            .child(
                                div().child(
                                    Button::new("retry-jre-catalog", tr!("重试"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .size(ControlSize::Small)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.load_jre_releases(vendor, major, window, cx);
                                        })),
                                ),
                            )
                    },
                ))
                .children(
                    (dialog.catalog_key.is_some()
                        && dialog.query.is_none()
                        && dialog.error.is_none()
                        && dialog.catalog.is_empty())
                    .then(|| {
                        status(
                            tr!("当前平台没有可用的 JRE 版本。"),
                            StatusTone::Neutral,
                            cx,
                        )
                    }),
                )
                .children((!dialog.catalog.is_empty()).then(|| {
                    select_field(
                        "jre-version",
                        tr!("具体版本"),
                        tr!("选择具体版本"),
                        &dialog.version,
                        cx,
                    )
                }))
                .children(installed.then(|| status(tr!("此版本已安装。"), StatusTone::Success, cx)))
                .child(
                    row()
                        .justify_end()
                        .gap(SPACE_S2)
                        .child(
                            Button::new("cancel-jre", tr!("取消"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.close_jre_picker(window, cx)
                                })),
                        )
                        .child(
                            Button::new(
                                "submit-jre",
                                if queued {
                                    tr!("查看进度")
                                } else {
                                    tr!("下载安装")
                                },
                            )
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(release.is_none() || installed))
                            .on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.submit_jre_picker(window, cx)
                                }),
                            ),
                        ),
                );

        Some(
            FormDialog::new(tr!("下载 JRE"), &dialog.focus)
                .render(
                    body,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| view.close_jre_picker(window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }
}
