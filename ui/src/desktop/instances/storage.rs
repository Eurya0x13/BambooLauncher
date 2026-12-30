use super::*;
use crate::minecraft;
use anyhow::ensure;
pub(in crate::desktop) use bamboo_ui_storage::*;
use bamboo_ui_widgets::storage::StorageChart;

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

        let previous = match self.detail.storage.take() {
            Some(Page::Ready(report)) => Some(report),
            _ => None,
        };
        self.detail.storage = Some(Page::Working(previous));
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
                    && matches!(view.detail.storage, Some(Page::Working(_)))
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
            .state(if matches!(self.detail.storage, Some(Page::Working(_))) {
                ButtonState::Loading
            } else {
                ButtonState::disabled_if(self.instance_busy(id))
            })
            .on_click(cx.listener(move |view, _, _, cx| view.inspect_storage(id, None, cx)))
    }

    pub(super) fn storage_panel(&self, id: ItemId, cx: &Context<Self>) -> ToolPanel {
        let report = match &self.detail.storage {
            None => return ToolPanel::new(muted(tr!("此实例正在安装或运行。"), cx)),
            Some(Page::Working(None)) => return ToolPanel::waiting(tr!("正在检查存储空间")),
            Some(Page::Failed(error)) => {
                return ToolPanel::new(status(error.clone(), StatusTone::Danger, cx));
            }
            Some(Page::Ready(report) | Page::Working(Some(report))) => report,
        };
        let busy = self.instance_busy(id);
        let colors = palette(cx);
        let parts = report
            .lines
            .iter()
            .map(|&(label, bytes)| (tr!(label), bytes));
        let breakdown = StorageChart::new(
            "instance-storage",
            tr!("文件合计"),
            "",
            parts.collect(),
            size,
        );
        let mut body = column().child(breakdown).child(
            TEXT_SETTINGS_SUPPORTING.apply(muted(
                tr!("按文件大小统计，共享内容无需重复计算。清理仅移除无引用备份对象和可重新下载的缓存副本。"),
                cx,
            ))
        );
        if report.cache_busy {
            body = body.child(
                TEXT_SETTINGS_SUPPORTING
                    .apply(muted(tr!("尚有下载任务，已保留全部下载缓存和断点。"), cx)),
            );
        }
        let mut footer = row().justify_between().child(
            column()
                .flex_1()
                .gap(ui_length(SPACE_S1))
                .child(TEXT_LABEL.label(div().text_color(colors.text_muted), tr!("可清理缓存")))
                .child(TEXT_ACTION.label(div(), size(report.plan.bytes()))),
        );
        if report.plan.count() > 0 {
            let review = Button::new("storage-review", tr!("预览清理"))
                .tile()
                .variant(ButtonVariant::Secondary)
                .state(ButtonState::disabled_if(busy))
                .on_click(cx.listener(move |view, _, window, cx| {
                    let Some(Page::Ready(report)) = &view.detail.storage else {
                        return;
                    };
                    let approved = (report.roots.clone(), report.plan.clone());
                    let message = tr!(
                        "清理后重新下载相同内容可能需要联网。不会删除游戏文件、存档、备份记录或未完成的下载。"
                    );
                    view.confirm(
                        tr!("清理缓存"),
                        message.into(),
                        approved.1.preview(),
                        tr!("清理缓存"),
                        ButtonVariant::Danger,
                        window,
                        cx,
                        move |view, _, cx| view.inspect_storage(id, Some(approved), cx),
                    );
                }));
            footer = footer.child(review);
        }
        ToolPanel::new(body).footer(footer)
    }
}
