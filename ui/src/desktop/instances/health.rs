use super::*;
use crate::desktop::launch::history;
use crate::minecraft::{
    self, diagnostics,
    launch::{Request, health},
};

use bamboo_ui_widgets::settings::{Section, SettingRow};

pub(super) enum State {
    Running(bool, Box<Summary>),
    Ready(Box<Summary>),
    Error(String),
}

type Row = (StatusTone, String);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Java,
    Files,
    Assets,
    Graphics,
    Mods,
    History,
}

#[derive(Default)]
pub(super) struct Summary {
    run: uuid::Uuid,
    entries: [Option<Row>; 6],
    mod_findings: bool,
    failure: Option<uuid::Uuid>,
    #[cfg(target_os = "android")]
    advice: Option<minecraft::launch::android_advice::Advice>,
}

impl Summary {
    fn record(&mut self, slot: Slot, row: Row) {
        self.entries[slot as usize] = Some(row);
    }

    fn damaged(&self, slots: &[Slot]) -> bool {
        slots
            .iter()
            .any(|slot| matches!(self.entries[*slot as usize], Some((StatusTone::Danger, _))))
    }

    fn repairable(&self) -> bool {
        self.damaged(&[Slot::Java, Slot::Files, Slot::Assets])
    }
}

impl State {
    fn row(&self, index: usize) -> (StatusTone, &str) {
        let summary = match self {
            Self::Running(_, summary) | Self::Ready(summary) => summary,
            Self::Error(_) => return (StatusTone::Neutral, tr!("等待检查")),
        };
        if let Some((tone, text)) = &summary.entries[index] {
            return (*tone, text);
        }
        if matches!(self, Self::Running(true, _)) && summary.entries.iter().all(Option::is_none) {
            return (StatusTone::Active, tr!("正在修复并复检"));
        }
        #[cfg(target_os = "android")]
        let prerequisite = Slot::Files;
        #[cfg(not(target_os = "android"))]
        let prerequisite = Slot::Java;
        if index == Slot::Graphics as usize && summary.entries[prerequisite as usize].is_none() {
            return (StatusTone::Neutral, tr!("等待检查"));
        }
        (StatusTone::Active, tr!("正在检查实例"))
    }
}

fn result_row(result: Result<String, &anyhow::Error>) -> Row {
    match result {
        Ok(text) => (StatusTone::Success, text),

        Err(error) => {
            let lines = error.chain().map(ToString::to_string).collect::<Vec<_>>();
            (StatusTone::Danger, lines.join("\n"))
        }
    }
}

fn check_row(check: health::Check<'_>) -> (Slot, Row) {
    match check {
        health::Check::Java(java) => (Slot::Java, result_row(java.as_ref().cloned())),
        health::Check::Files(files) => (Slot::Files, file_row(files)),
        health::Check::Assets(files) => (Slot::Assets, file_row(files)),
        health::Check::Graphics(Ok(g)) => (
            Slot::Graphics,
            (
                if g.warning {
                    StatusTone::Warning
                } else {
                    StatusTone::Success
                },
                std::iter::once(g.route.as_str())
                    .chain(g.details.iter().map(String::as_str))
                    .chain([tr!("图形预检仅显示启动时的选择，实际驱动以游戏日志为准。")])
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        ),
        health::Check::Graphics(Err(error)) => {
            (Slot::Graphics, (StatusTone::Warning, format!("{error:#}")))
        }
    }
}

fn file_row(files: &anyhow::Result<usize>) -> Row {
    result_row(files.as_ref().map(|n| tr_format!("已核对 {} 个文件", n)))
}

impl State {
    /// Revisiting the same instance can start another snapshot before the old reader exits.
    fn pending(&mut self, run: uuid::Uuid) -> Option<&mut Summary> {
        match self {
            Self::Running(_, summary) if summary.run == run => Some(summary),
            _ => None,
        }
    }
}

impl AppShell {
    pub(super) fn check_health(&mut self, id: ItemId, repair: bool, cx: &mut Context<Self>) {
        if matches!(self.detail.health, Some(State::Running(..))) {
            return;
        }
        let blocked = if repair {
            self.instance_busy(id)
        } else {
            self.inspection_blocked(id)
        };
        if blocked {
            self.detail.health = Some(State::Error(tr!("实例正在使用，请稍后重新检查。").into()));
            cx.notify();
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let (Some(directory), Some(content)) = (
            instance.directory.clone(),
            instance.content_directory().map(ToOwned::to_owned),
        ) else {
            return;
        };

        let global = &self.game_settings.saved;
        let mut req = Request {
            root: match minecraft::data_dir() {
                Ok(root) => root,
                Err(e) => {
                    self.detail.health = Some(State::Error(e.to_string()));
                    cx.notify();
                    return;
                }
            },
            instance: directory,
            content: content.clone(),
            version: instance.version.clone(),
            launch_version: instance
                .launch_version
                .clone()
                .unwrap_or_else(|| instance.version.clone()),
            loader: instance.loader,
            loader_build: instance.build.clone(),
            game: instance.options.resolve(&global.game),
            #[cfg(not(target_os = "android"))]
            window_mode: global.window_mode,
            check_integrity: true,
            download_source: global.download_source,
            language: None,
            player: String::new(),
            uuid: uuid::Uuid::nil(),
            login: Default::default(),
            server: None,
        };

        if repair {
            self.repairing.insert(content.clone());
        }
        let run = uuid::Uuid::new_v4();
        let summary = Summary {
            run,
            ..Default::default()
        };
        self.detail.health = Some(State::Running(repair, Box::new(summary)));
        reset_scroll(&self.detail.scroll);

        let (send, updates) = async_channel::unbounded();
        let work = cx.background_executor().spawn(async move {
            let progress = |check: health::Check<'_>| {
                let _ = send.try_send(check_row(check));
            };
            health::inspect_batch(&mut req, repair, progress, |req| {
                std::thread::scope(|scope| {
                    let history = scope.spawn(|| {
                        let (row, record) = match history::last_failure(&req.instance) {
                            Ok(Some((record, when))) => ((StatusTone::Warning, when), Some(record)),
                            Ok(None) => (
                                (StatusTone::Success, tr!("未发现异常退出记录").into()),
                                None,
                            ),
                            Err(error) => ((StatusTone::Warning, error.to_string()), None),
                        };
                        let _ = send.try_send((Slot::History, row));
                        record
                    });
                    let mods = diagnostics::audit(
                        &req.content.join("game/mods"),
                        req.loader,
                        &req.version,
                        req.loader_build.as_deref(),
                    );
                    let mod_findings = mods.as_ref().is_ok_and(|audit| !audit.findings.is_empty());
                    let row = match mods {
                        Ok(audit) => (
                            if mod_findings {
                                StatusTone::Warning
                            } else {
                                StatusTone::Success
                            },
                            tr_format!(
                                "已检查 {} 个文件 - {} 条提示",
                                audit.checked,
                                audit.findings.len()
                            ),
                        ),
                        Err(error) => (StatusTone::Danger, error.to_string()),
                    };
                    let _ = send.try_send((Slot::Mods, row));
                    Summary {
                        mod_findings,
                        failure: history.join().expect("history inspection panicked"),
                        #[cfg(target_os = "android")]
                        advice: minecraft::launch::android_advice::Advice::read(
                            &req.instance,
                            !matches!(req.loader, minecraft::Loader::Vanilla),
                            req.game.render_percent.unwrap_or(100),
                        ),
                        ..Default::default()
                    }
                })
            })
        });
        cx.spawn(async move |view, cx| {
            while let Ok((slot, entry)) = updates.recv().await {
                let _ = view.update(cx, |view, cx| {
                    if view.detail.instance == Some(id)
                        && let Some(summary) =
                            view.detail.health.as_mut().and_then(|s| s.pending(run))
                    {
                        summary.record(slot, entry);
                        cx.notify();
                    }
                });
            }

            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if repair {
                    view.repairing.remove(&content);
                }
                if view.detail.instance == Some(id)
                    && let Some(partial) = view.detail.health.as_mut().and_then(|s| s.pending(run))
                {
                    view.detail.health = Some(match result {
                        Ok((_, mut summary)) => {
                            summary.entries = std::mem::take(&mut partial.entries);
                            State::Ready(Box::new(summary))
                        }
                        Err(error) => State::Error(format!("{error:#}")),
                    });
                } else if let Err(error) = result {
                    view.notify_error(format!("{error:#}"), cx);
                } else if repair {
                    view.notify_success(tr!("实例复检完成"), cx);
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn health_refresh(&self, id: ItemId, cx: &Context<Self>) -> Button {
        Button::icon_only("check-instance", tr!("重新检查"), IconName::RefreshCw)
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(
                self.inspection_blocked(id)
                    || matches!(self.detail.health, None | Some(State::Running(..))),
            ))
            .on_click(cx.listener(move |view, _, _, cx| view.check_health(id, false, cx)))
    }

    fn health_repair(&self, id: ItemId, busy: bool, cx: &Context<Self>) -> Button {
        Button::new("repair-instance", tr!("修复并复检"))
            .tile()
            .variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(busy))
            .on_click(cx.listener(move |view, _, win, cx| {
                let message = tr!(
                    "按当前设置补齐 Java、游戏文件、资源与加载器，再检查一次。不会启动游戏或更改模组。"
                );
                view.confirm(
                    tr!("文件与运行时修复"),
                    message.into(),
                    Vec::new(),
                    tr!("修复并复检"),
                    ButtonVariant::Primary,
                    win,
                    cx,
                    move |v, _, cx| v.check_health(id, true, cx),
                );
            }))
    }

    pub(super) fn health_panel(&self, id: ItemId, cx: &Context<Self>) -> ToolPanel {
        let busy = self.instance_busy(id);

        let Some(state) = &self.detail.health else {
            return ToolPanel::new(muted(tr!("实例还未安装完成"), cx));
        };

        let summary = match state {
            State::Running(_, summary) | State::Ready(summary) => summary,
            State::Error(error) => {
                return ToolPanel::new(status(error.clone(), StatusTone::Danger, cx));
            }
        };
        let labels = [
            (IconName::Cpu, tr!("JVM 检查")),
            (IconName::Package, tr!("游戏与依赖")),
            (IconName::Layers2, tr!("游戏资源")),
            (IconName::Monitor, tr!("图形配置")),
            (IconName::Puzzle, tr!("模组依赖检查")),
            (IconName::ScrollText, tr!("最近一次异常退出")),
        ];
        let colors = palette(cx);
        let mut checks = Section::on(colors.paper()).with_symbols();
        for (index, (glyph, label)) in labels.into_iter().enumerate() {
            let (tone, description) = state.row(index);
            let marker = if matches!(tone, StatusTone::Active) {
                crate::design_system::loading_mark(cx).into_any_element()
            } else {
                div()
                    .text_color(tone.color(colors))
                    .child(crate::design_system::sized_icon(
                        tone.marker().unwrap_or(IconName::Clock),
                        ICON_MEDIUM,
                    ))
                    .into_any_element()
            };
            let mut item =
                SettingRow::entry(label, description, cx).child(div().flex_none().child(marker));

            if index == Slot::Mods as usize && summary.mod_findings {
                item = item.child(
                    Button::new("health-mods", tr!("检查依赖"))
                        .tile()
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(move |v, _, win, cx| v.open_mod_audit(id, win, cx))),
                );
            }

            if index == Slot::History as usize
                && let Some(record) = summary.failure
            {
                item = item.child(
                    Button::new("health-logs", tr!("查看记录"))
                        .tile()
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(move |view, _, win, cx| {
                            view.set_detail_tab(DetailTab::Logs, win, cx);
                            view.detail.logs.select_record(record);
                        })),
                );
            }

            let entry = SettingRow::with_icon(Some(glyph), item.into_any_element(), cx);
            checks = checks.child(bamboo_ui_widgets::list::ListRow::item(
                ("health-result", index),
                entry,
            ));
        }

        let mut panel = ToolPanel::new(checks.build());
        if matches!(state, State::Ready(_)) && summary.repairable() {
            panel = panel.action(self.health_repair(id, busy, cx));
        }
        #[cfg(target_os = "android")]
        if let Some(advice) = &summary.advice
            && self
                .library
                .instance(id)
                .is_some_and(|i| i.shared_directory.is_none())
        {
            panel.body = column()
                .child(panel.body)
                .child(self.advice_button(id, advice, busy, cx));
        }

        panel
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/instance_health.rs"]
mod tests;
