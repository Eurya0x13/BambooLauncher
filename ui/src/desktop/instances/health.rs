use super::*;
use crate::desktop::launch::history;
use crate::minecraft::{
    self, diagnostics,
    launch::{Request, health},
};
#[cfg(not(target_os = "android"))]
use gpui_kit::component::tooltip::Tooltip;

pub(super) enum State {
    Running(bool, Box<Summary>),
    Ready(Box<Summary>),
    Error(String),
}

#[derive(Default)]
pub(super) struct Summary {
    entries: Vec<(StatusTone, String)>,
    mod_findings: bool,
    failure: Option<uuid::Uuid>,
    #[cfg(target_os = "android")]
    advice: Option<minecraft::launch::android_advice::Advice>,
}

fn result_row(result: Result<String, &anyhow::Error>) -> (StatusTone, String) {
    match result {
        Ok(text) => (StatusTone::Success, text),
        #[cfg(target_os = "android")]
        Err(error) => (StatusTone::Danger, format!("{error:#}")),
        #[cfg(not(target_os = "android"))]
        Err(error) => {
            let lines = error.chain().map(ToString::to_string).collect::<Vec<_>>();
            (StatusTone::Danger, lines.join("\n"))
        }
    }
}

fn check_row(check: health::Check<'_>) -> (StatusTone, String) {
    match check {
        health::Check::Java(java) => result_row(java.as_ref().cloned()),
        health::Check::Files(files) | health::Check::Assets(files) => {
            result_row(files.as_ref().map(|n| tr_format!("已核对 {} 个文件", n)))
        }
        health::Check::Graphics(Ok(g)) => (
            if g.warning {
                StatusTone::Warning
            } else {
                StatusTone::Neutral
            },
            std::iter::once(g.route.as_str())
                .chain(g.details.iter().map(String::as_str))
                .chain([tr!("图形预检仅显示启动时的选择，实际驱动以游戏日志为准。")])
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        health::Check::Graphics(Err(error)) => (StatusTone::Warning, format!("{error:#}")),
    }
}

fn discard_report(state: &mut Option<State>) -> bool {
    if matches!(state, Some(State::Ready(_) | State::Error(_))) {
        *state = None;
        return true;
    }

    false
}

impl AppShell {
    pub(in crate::desktop) fn needs_file_repair(&self, id: ItemId) -> bool {
        self.detail.instance == Some(id)
            && matches!(&self.detail.health, Some(State::Ready(s))
            if s.entries.iter().skip(1).take(2).any(|(tone,_)|
                matches!(tone,StatusTone::Danger)))
    }

    // A launch can install Java, repair files and change the last game report.
    // Only repeat an explicitly requested check when its panel is still open.
    pub(in crate::desktop) fn refresh_launch_health(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.detail.instance == Some(id)
            && discard_report(&mut self.detail.health)
            && self.route == Route::Detail(id)
            && self.detail.tab == DetailTab::Tools
            && self.detail.tool == Some(tools::Tool::Health)
        {
            self.check_health(id, false, cx);
        }
    }

    pub(super) fn check_health(&mut self, id: ItemId, repair: bool, cx: &mut Context<Self>) {
        if self.instance_busy(id) {
            if !matches!(self.detail.health, Some(State::Running(..))) {
                self.detail.health =
                    Some(State::Error(tr!("实例正在使用，请稍后重新检查。").into()));
            }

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

        self.repairing.insert(content.clone());
        self.detail.health = Some(State::Running(repair, Box::default()));
        reset_scroll(&self.detail.scroll);

        // Four engine checks and the mod audit stream back before the final log lookup.
        let (send, updates) = async_channel::unbounded();
        let work = cx.background_executor().spawn(async move {
            let progress = |check: health::Check<'_>| {
                let _ = send.try_send(check_row(check));
            };

            if repair {
                health::repair_with_progress(&mut req, progress)?;
            } else {
                health::inspect_with_progress(&req, progress)?;
            }

            let mods = diagnostics::audit(
                &req.content.join("game/mods"),
                req.loader,
                &req.version,
                req.loader_build.as_deref(),
            );
            let findings = mods.as_ref().is_ok_and(|audit| !audit.findings.is_empty());
            let _ = send.try_send(match mods {
                Ok(audit) => (
                    if findings {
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
            });
            let failure = history::last_failure(&req.instance);
            let record = match failure {
                Ok(Some((record, when))) => {
                    let _ = send.try_send((StatusTone::Warning, when));
                    Some(record)
                }
                Ok(None) => {
                    let _ = send.try_send((StatusTone::Success, tr!("未发现异常退出记录").into()));
                    None
                }
                Err(error) => {
                    let _ = send.try_send((StatusTone::Warning, error.to_string()));
                    None
                }
            };

            Ok::<_, anyhow::Error>(Summary {
                entries: Vec::new(),
                mod_findings: findings,
                failure: record,
                #[cfg(target_os = "android")]
                advice: minecraft::launch::android_advice::Advice::read(
                    &req.instance,
                    !matches!(req.loader, minecraft::Loader::Vanilla),
                    req.game.render_percent.unwrap_or(100),
                ),
            })
        });
        cx.spawn(async move |view, cx| {
            while let Ok(entry) = updates.recv().await {
                let _ = view.update(cx, |view, cx| {
                    if view.detail.instance == Some(id)
                        && let Some(State::Running(_, summary)) = &mut view.detail.health
                    {
                        summary.entries.push(entry);
                        cx.notify();
                    }
                });
            }

            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.repairing.remove(&content);

                if view.detail.instance == Some(id)
                    && let Some(State::Running(_, partial)) = &mut view.detail.health
                {
                    view.detail.health = Some(match result {
                        Ok(mut summary) => {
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
                self.instance_busy(id) || self.detail.health.is_none(),
            ))
            .on_click(cx.listener(move |view, _, _, cx| view.check_health(id, false, cx)))
    }

    fn health_repair(&self, id: ItemId, busy: bool, cx: &Context<Self>) -> Button {
        Button::new("repair-instance", tr!("修复并复检"))
            .tile().variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(busy)).on_click(cx.listener(move |view, _, win, cx| {
                view.confirm(
                    tr!("文件与运行时修复"),
                    tr!("按当前设置补齐 Java、游戏文件、资源与加载器，再检查一次。不会启动游戏或更改模组。").into(),
                    Vec::new(), tr!("修复并复检"), ButtonVariant::Primary, win, cx,
                    move |v, _, cx| v.check_health(id, true, cx),
                );
            }))
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn health_summary(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let state = self.detail.health.as_ref();
        let entries = match state {
            Some(State::Running(_, s) | State::Ready(s)) => s.entries.as_slice(),
            _ => &[],
        };
        let issues = entries
            .iter()
            .filter(|(tone, _)| matches!(tone, StatusTone::Warning | StatusTone::Danger))
            .count();
        let repairable = entries
            .iter()
            .take(3)
            .any(|(tone, _)| matches!(tone, StatusTone::Danger));
        let title = match state {
            Some(State::Running(true, _)) => tr!("正在修复并复检").to_owned(),
            Some(State::Running(..)) => tr!("正在检查实例").to_owned(),
            Some(State::Error(e)) => e.clone(),
            None => tr!("实例还未安装完成").to_owned(),
            _ if issues > 0 => tr_format!("发现 {} 个问题", issues),
            _ => tr!("检查完成").to_owned(),
        };
        let header = Button::with_content(
            "open-health-summary",
            tr!("实例健康检查"),
            row()
                .min_w_0()
                .gap(SPACE_S3)
                .child(
                    div()
                        .text_color(if repairable { c.danger } else { c.accent })
                        .child(icon(IconName::Activity)),
                )
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap_0()
                        .child(TEXT_H3.apply(div().truncate().child(title)))
                        .child(TEXT_CAPTION.apply(muted(tr!("查看详情"), cx))),
                ),
        )
        .tile()
        .full_width()
        .variant(ButtonVariant::Ghost)
        .track_focus(&self.detail.tool_triggers[0])
        .on_click(cx.listener(move |v, _, w, cx| v.open_tool(id, tools::Tool::Health, w, cx)));
        let labels = [
            tr!("JVM 检查"),
            tr!("游戏与依赖"),
            tr!("游戏资源"),
            tr!("图形配置"),
            tr!("模组依赖检查"),
            tr!("最近一次异常退出"),
        ];
        let cells = labels.chunks(2).enumerate().map(|(line, pair)| {
            row()
                .gap(SPACE_S3)
                .children(pair.iter().enumerate().map(|(col, label)| {
                    let index = line * 2 + col;
                    let (tone, text) = entries
                        .get(index)
                        .map(|(tone, value)| (*tone, value.lines().next().unwrap_or_default()))
                        .unwrap_or((StatusTone::Neutral, tr!("等待检查")));
                    let full_text = (text.chars().count() > 25).then(|| text.to_owned());
                    let ink = if matches!(tone, StatusTone::Danger | StatusTone::Warning) {
                        tone.color(c)
                    } else {
                        c.text_muted
                    };
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap(SPACE_S2)
                        .min_h(ui_length(BUTTON_LARGE))
                        .child(
                            div()
                                .text_color(tone.color(c))
                                .child(icon(tone.marker().unwrap_or(IconName::Clock))),
                        )
                        .child(
                            column()
                                .flex_1()
                                .gap_0()
                                .child(TEXT_LABEL.apply(div().child(*label)))
                                .child(TEXT_CAPTION.apply(
                                    div().truncate().text_color(ink).child(text.to_owned()),
                                )),
                        )
                        .id(("instance-check", index))
                        .when_some(full_text, |cell, text| {
                            cell.aria_description(text.clone())
                                .tooltip(move |window, cx| {
                                    Tooltip::new(text.clone()).build(window, cx)
                                })
                        })
                }))
        });
        column()
            .w_full()
            .flex_shrink_0()
            .p(SPACE_S4)
            .gap(SPACE_S1)
            .bg(c.floating_surface())
            .rounded(RADIUS_PANEL)
            .shadow(detail_shadow(c))
            .g2(Curve::Panel)
            .child(
                row()
                    .pb(SPACE_S3)
                    .relative()
                    .child(crate::design_system::Divider::Bottom)
                    .child(div().flex_1().min_w_0().child(header))
                    .child(self.health_refresh(id, cx))
                    .children(
                        repairable.then(|| self.health_repair(id, self.instance_busy(id), cx)),
                    ),
            )
            .children(cells)
    }

    pub(super) fn health_panel(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let busy = self.instance_busy(id);
        let mut panel = column().gap(SPACE_S2);

        let Some(state) = &self.detail.health else {
            return panel.child(muted(tr!("实例还未安装完成"), cx));
        };

        let repair = self.health_repair(id, busy, cx);
        let summary = match state {
            State::Running(_, summary) | State::Ready(summary) => summary,
            State::Error(error) => return panel.child(muted(error.clone(), cx)),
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

        for (index, (glyph, label)) in labels.into_iter().enumerate() {
            let completed = summary.entries.get(index);
            let active = index == summary.entries.len();

            let (tone, description) = match completed {
                Some((tone, text)) => (*tone, text.as_str()),
                None if active => (
                    StatusTone::Active,
                    if index == 0 && matches!(state, State::Running(true, _)) {
                        tr!("正在修复并复检")
                    } else {
                        tr!("正在检查实例")
                    },
                ),
                None => (StatusTone::Neutral, tr!("等待检查")),
            };

            let mark = if cfg!(target_os = "android") {
                crate::desktop::widgets::icon_tile(BUTTON_SMALL, cx)
            } else {
                div()
                    .flex_none()
                    .text_color(colors.text_muted)
                    .size(ui_length(BUTTON_MEDIUM))
                    .flex()
                    .items_center()
                    .justify_center()
            };

            let mark = if active {
                mark.child(crate::design_system::loading_spinner(ICON_MEDIUM, cx))
            } else {
                mark.child(icon(glyph))
            };

            let mut item = row()
                .w_full()
                .when_else(
                    cfg!(target_os = "android"),
                    |item| {
                        item.rounded(RADIUS_CONTROL)
                            .border(STROKE_CONTROL)
                            .border_color(colors.border)
                            .p(SPACE_S3)
                    },
                    |item| {
                        item.gap(SPACE_S2)
                            .py(SPACE_S2)
                            .pl(SPACE_S1)
                            .pr(SPACE_S3)
                            .bg(colors.canvas)
                            .g2(Curve::Control)
                    },
                )
                .child(mark)
                .child(
                    column()
                        .flex_1()
                        .gap(SPACE_S1)
                        .child(status(label, tone, cx))
                        .child(TEXT_CAPTION.apply(muted(description.to_owned(), cx))),
                );

            if index == 4 && summary.mod_findings {
                item = item.child(
                    Button::new("health-mods", tr!("检查依赖"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(move |v, _, win, cx| v.open_mod_audit(id, win, cx))),
                );
            }

            if index == 5
                && let Some(record) = summary.failure
            {
                item = item.child(
                    Button::new("health-logs", tr!("查看记录"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(move |view, _, win, cx| {
                            view.set_detail_tab(DetailTab::Logs, win, cx);
                            view.detail.logs.select_record(record);
                        })),
                );
            }

            panel = panel.child(item);
        }

        if matches!(state, State::Ready(_))
            && summary
                .entries
                .iter()
                .take(3)
                .any(|(tone, _)| matches!(tone, StatusTone::Danger))
        {
            panel = panel.child(row().justify_end().child(repair));
        }

        #[cfg(target_os = "android")]
        if let Some(advice) = &summary.advice
            && self
                .library
                .instance(id)
                .is_some_and(|i| i.shared_directory.is_none())
        {
            panel = panel.child(self.advice_button(id, advice, busy, cx));
        }

        panel
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/instance_health.rs"]
mod tests;
