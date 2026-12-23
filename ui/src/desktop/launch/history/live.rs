use super::*;
use crate::minecraft::launch::{self, process::Stop};
use std::time::{Duration, Instant};

pub(super) struct Tail {
    record: Uuid,
    scroll: ScrollHandle,
    path: PathBuf,
    stamp: Option<Stamp>,
    text: String,
    next: Instant,
    pending: bool,
}

fn latest(path: &Path, previous: Option<Stamp>) -> (Option<Stamp>, Option<String>) {
    let Some(current) = stamp(path) else {
        return (None, Some(tr!("等待游戏写入日志").to_owned()));
    };

    if previous.as_ref() == Some(&current) {
        return (previous, None);
    }

    let text = match read_tail(path) {
        Ok(data) => {
            let mut lines = data.lines().rev().take(16).collect::<Vec<_>>();
            lines.reverse();
            lines.join("\n")
        }
        Err(e) => return (None, Some(e.to_string())),
    };
    (Some(current), Some(text))
}

impl AppShell {
    // Reuse the existing game receiver. No new timers or reads off the visible log tab.
    pub(in crate::desktop::launch) fn refresh_live_log(
        &mut self,
        id: ItemId,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Detail(id) || self.detail.tab != DetailTab::Logs {
            return;
        }

        let Some(tail) = &mut self.detail.logs.live else {
            return;
        };

        if tail.pending
            || Instant::now() < tail.next
            || self
                .game_launch
                .sessions
                .get(&id)
                .is_none_or(|s| s.record_id != tail.record)
        {
            return;
        }

        let path = tail.path.clone();
        let record = tail.record;
        let previous = tail.stamp.take();

        tail.pending = true;
        let source = path.clone();
        let read = cx
            .background_executor()
            .spawn(async move { latest(&source, previous) });
        cx.spawn(async move |view, cx| {
            let (stamp, content) = read.await;
            let _ = view.update(cx, |view, cx| {
                let Some(tail) = view
                    .detail
                    .logs
                    .live
                    .as_mut()
                    .filter(|t| t.record == record && t.path == path)
                else {
                    return;
                };

                tail.stamp = stamp;
                tail.pending = false;
                tail.next = Instant::now() + Duration::from_millis(600);

                if let Some(content) = content
                    && tail.text != content
                {
                    if tail.scroll.offset().y + tail.scroll.max_offset().y <= SPACE_S1 {
                        tail.scroll.scroll_to_bottom();
                    }

                    tail.text = content;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desktop) fn stop_instance(
        &mut self,
        id: ItemId,
        record: Uuid,
        mode: Stop,
        cx: &mut Context<Self>,
    ) {
        let accepted = self
            .game_launch
            .sessions
            .get(&id)
            .filter(|s| s.record_id == record)
            .and_then(|s| s.process.as_ref())
            .is_some_and(|p| p.stop_game(mode));

        if accepted {
            self.notify_message(
                if mode == Stop::Force {
                    tr!("已请求强制结束")
                } else {
                    tr!("已请求游戏退出")
                },
                cx,
            );
        } else {
            self.notify_warning(tr!("游戏已退出或请求已发送"), cx);
        }
    }

    pub(super) fn process_panel(&self, id: ItemId, cx: &Context<Self>) -> Option<(Div, bool)> {
        let mut sessions = self
            .game_launch
            .sessions
            .iter()
            .filter_map(|(&key, s)| {
                let pid = s.process.as_ref()?.process_id()?;
                let item = self.library.instance(key)?;
                Some((key, item, s, pid))
            })
            .collect::<Vec<_>>();

        if sessions.is_empty() {
            return None;
        }

        sessions.sort_by_key(|(key, _, _, _)| *key);
        let mut panel = self
            .workspace_panel(cx)
            .gap(SPACE_S2)
            .child(TEXT_H3.apply(div().child(tr!("运行中的游戏"))))
            .child(
                row()
                    .flex_wrap()
                    .gap(SPACE_S2)
                    .children(sessions.iter().map(|(key, item, _, pid)| {
                        let key = *key;

                        Button::new(("live-game", key), format!("{} - PID {pid}", item.name))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .size(ControlSize::Small)
                            .selected(key == id)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                if key != id {
                                    view.show_detail(
                                        key,
                                        Route::Instances,
                                        DetailTab::Logs,
                                        window,
                                        cx,
                                    );
                                }
                            }))
                    })),
            );

        let Some((_, item, session, _)) = sessions.into_iter().find(|(key, _, _, _)| *key == id)
        else {
            return Some((panel, false));
        };

        let record = session.record_id;
        let name = item.name.clone();
        let tail = self
            .detail
            .logs
            .live
            .as_ref()
            .filter(|t| t.record == record);
        let sources = [
            (
                "live-launcher",
                tr!("启动输出"),
                launch::log_path(item.directory.as_deref()?),
            ),
            (
                "live-game-log",
                tr!("游戏日志"),
                session.game_dir.join("logs/latest.log"),
            ),
        ];
        let buttons = row()
            .flex_wrap()
            .gap(SPACE_S2)
            .children(sources.into_iter().map(|(key, label, path)| {
                let active = tail.is_some_and(|t| t.path == path);

                Button::new(key, label)
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .selected(active)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        reset_scroll(&view.detail.scroll);
                        view.detail.logs.live = (!active).then(|| Tail {
                            record,
                            scroll: ScrollHandle::new(),
                            path: path.clone(),
                            stamp: None,
                            text: tr!("正在读取游戏日志").into(),
                            next: Instant::now(),
                            pending: false,
                        });
                        view.refresh_live_log(id, cx);
                        cx.notify();
                    }))
            }));

        panel = panel.child(
            row()
                .flex_wrap()
                .justify_between()
                .gap(SPACE_S2)
                .child(
                    row()
                        .flex_wrap()
                        .gap(SPACE_S2)
                        .child(status(tr!("实时日志"), StatusTone::Active, cx))
                        .child(buttons),
                )
                .child(
                    row()
                        .gap(SPACE_S2)
                        .child(
                            Button::new("exit-game", tr!("请求退出"))
                                .tile()
                                .size(ControlSize::Small)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.stop_instance(id, record, Stop::Request, cx)
                                })),
                        )
                        .child(
                            Button::new("kill-game", tr!("强制结束"))
                                .tile()
                                .size(ControlSize::Small)
                                .variant(ButtonVariant::DangerOutline)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.confirm(
                                        tr!("强制结束游戏"),
                                        tr_format!(
                                            "强制结束「{}」可能丢失未保存的进度或损坏存档。",
                                            name
                                        ),
                                        vec![],
                                        tr!("强制结束"),
                                        ButtonVariant::Danger,
                                        window,
                                        cx,
                                        move |view, _, cx| {
                                            view.stop_instance(id, record, Stop::Force, cx)
                                        },
                                    );
                                })),
                        ),
                ),
        );

        if let Some(tail) = tail {
            panel = panel.child(
                self.log_viewport("game-live-output", &tail.scroll, tail.text.clone(), cx)
                    .flex_1(),
            );
        }

        Some((panel, tail.is_some()))
    }
}

#[cfg(test)]
#[path = "../../../../../test/ui/desktop/live_log.rs"]
mod tests;
