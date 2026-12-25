use super::*;
use crate::{design_system::loading_indicator, minecraft};
use anyhow::ensure;
pub(in crate::desktop) use bamboo_ui_storage::*;

impl AppShell {
    pub(super) fn load_tool_storage(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.detail.storage.is_none() {
            self.inspect_storage(id, None, cx);
        }
    }

    fn inspect_storage(
        &mut self,
        id: ItemId,
        approval: Option<(Roots, Sweep)>,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) || self.detail.instance != Some(id) {
            return;
        }

        let Some(item) = self.library.instance(id) else {
            return;
        };

        let (Some(instance), Some(content)) = (
            item.directory.clone(),
            item.content_directory().map(ToOwned::to_owned),
        ) else {
            return;
        };

        let cleaning = approval.is_some();

        self.detail.storage = Some(Page::Working);
        self.repairing.insert(content.clone());
        cx.notify();
        let physical = content.clone();
        let work = cx.background_executor().spawn(async move {
            let roots = Roots {
                instance,
                content: physical,
                data: minecraft::data_dir()?,
                private: minecraft::private_data_dir()?,
            };

            if let Some((before, plan)) = approval {
                ensure!(roots == before, tr!("清理清单已变化，请重新扫描。"));
                roots.clean(&plan)?;
            }

            roots.scan()
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.repairing.remove(&content);
                let page = match result {
                    Ok(report) => {
                        if cleaning {
                            view.notify_success(tr!("已清理所选缓存"), cx);
                        }

                        Page::Ready(Box::new(report))
                    }
                    Err(error) => {
                        if cleaning {
                            view.notify_error(error.to_string(), cx);
                        }

                        Page::Failed(error.to_string())
                    }
                };

                if view.detail.instance == Some(id)
                    && matches!(view.detail.storage, Some(Page::Working))
                {
                    view.detail.storage = Some(page);
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn storage_refresh(&self, id: ItemId, cx: &Context<Self>) -> Button {
        Button::icon_only("analyze-storage", tr!("重新扫描"), IconName::RefreshCw)
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(
                self.instance_busy(id) || matches!(self.detail.storage, Some(Page::Working)),
            ))
            .on_click(cx.listener(move |view, _, _, cx| view.inspect_storage(id, None, cx)))
    }

    pub(super) fn storage_panel(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let busy = self.instance_busy(id);
        let colors = palette(cx);
        let mut panel = column().gap(SPACE_S2);

        match &self.detail.storage {
            None => panel.child(muted(tr!("此实例正在安装或运行。"), cx)),
            Some(Page::Working) => panel.child(loading_indicator(
                "measure-instance",
                tr!("正在检查存储空间"),
                cx,
            )),
            Some(Page::Failed(message)) => {
                panel.child(TEXT_CAPTION.apply(muted(message.clone(), cx)))
            }
            Some(Page::Ready(report)) => {
                let total = report
                    .lines
                    .iter()
                    .fold(0u64, |sum, (_, bytes)| sum.saturating_add(*bytes));
                let total_text = tr_format!("文件合计 {}", size(total));
                let desktop = !cfg!(target_os = "android");
                let mut summary = column().gap(SPACE_S2).when(desktop, |el| {
                    el.p(SPACE_S3).bg(colors.canvas).g2(Curve::Panel)
                });
                let heading = if desktop { TEXT_H2 } else { TEXT_LABEL };
                summary = summary.child(heading.apply(div().child(total_text)));
                let tones = [
                    colors.accent,
                    colors.memory_used,
                    colors.memory_allocated,
                    colors.warning,
                    colors.info,
                    colors.text_muted,
                    colors.success,
                ];

                if total > 0 {
                    summary = summary.child(
                        row()
                            .gap(STROKE_FOCUS)
                            .h(if desktop {
                                SPACE_S3
                            } else {
                                LINEAR_TRACK_HEIGHT
                            })
                            .overflow_hidden()
                            .children(
                                report
                                    .lines
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (_, bytes))| *bytes > 0)
                                    .map(|(index, (_, bytes))| {
                                        div()
                                            .h_full()
                                            .w(relative(*bytes as f32 / total as f32))
                                            .rounded_full()
                                            .bg(tones[index % tones.len()])
                                    }),
                            ),
                    );
                }

                panel = panel.child(summary);
                for (index, &(label, bytes)) in report.lines.iter().enumerate() {
                    panel = panel.child(
                        row()
                            .gap(SPACE_S2)
                            .child(
                                div()
                                    .size(SPACE_S2)
                                    .rounded_full()
                                    .bg(tones[index % tones.len()]),
                            )
                            .child(div().flex_1().child(field_row(tr!(label), size(bytes), cx))),
                    );
                }

                let cache = field_row(tr!("可清理缓存"), size(report.plan.bytes()), cx);
                panel = panel.child(if desktop {
                    div()
                        .px(SPACE_S3)
                        .py(SPACE_S1)
                        .bg(colors.canvas)
                        .g2(Curve::Control)
                        .child(cache)
                } else {
                    cache
                });
                panel = panel.child(TEXT_CAPTION.apply(muted(
                    tr!("按文件大小统计，共享内容无需重复计算。清理仅移除无引用备份对象和可重新下载的缓存副本。"),
                    cx,
                )));

                if report.cache_busy {
                    panel = panel.child(
                        TEXT_CAPTION
                            .apply(muted(tr!("尚有下载任务，已保留全部下载缓存和断点。"), cx)),
                    );
                }

                if report.plan.count() > 0 {
                    panel = panel.child(row().justify_end().child(
                        Button::new("storage-review", tr!("预览清理"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(busy))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let Some(Page::Ready(report)) = &view.detail.storage else {
                                    return;
                                };

                                let approved = (report.roots.clone(), report.plan.clone());
                                view.confirm(
                                    tr!("清理缓存"),
                                    tr!("清理后重新下载相同内容可能需要联网。不会删除游戏文件、存档、备份记录或未完成的下载。").into(),
                                    approved.1.preview(),
                                    tr!("清理缓存"),
                                    ButtonVariant::Danger,
                                    window,
                                    cx,
                                    move |view, _, cx| view.inspect_storage(id, Some(approved), cx),
                                );
                            })),
                    ));
                }

                panel
            }
        }
    }
}
