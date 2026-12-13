use super::*;
use crate::desktop::launch::history;
use crate::minecraft::{
    self, diagnostics,
    launch::{Request, health},
};

pub(super) enum State {
    Running(bool),
    Ready(Box<Summary>),
    Error(String),
}

pub(super) struct Summary {
    #[cfg(target_os = "android")]
    advice: Option<minecraft::launch::android_advice::Advice>,
    checks: health::Report,
    mods: std::io::Result<diagnostics::Audit>,
    failed: std::io::Result<Option<(uuid::Uuid, String)>>,
}

fn discard_report(state: &mut Option<State>) -> bool {
    if matches!(state, Some(State::Ready(_) | State::Error(_))) {
        *state = None;
        return true;
    }
    false
}

impl AppShell {
    // A launch can install Java, repair files and change the last game report.
    // Only repeat an explicitly requested check when its panel is still open.
    pub(in crate::desktop) fn refresh_launch_health(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.detail.instance == Some(id)
            && discard_report(&mut self.detail.health)
            && self.route == Route::Detail(id)
            && self.detail.tab == DetailTab::Tools
            && self.detail.tool.unwrap_or_default() == tools::Tool::Health
        {
            self.check_health(id, false, cx);
        }
    }

    fn check_health(&mut self, id: ItemId, repair: bool, cx: &mut Context<Self>) {
        if self.instance_busy(id) {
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
                    self.notify_error(e.to_string(), cx);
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
        self.detail.health = Some(State::Running(repair));
        let work = cx.background_executor().spawn(async move {
            let checked = if repair {
                health::repair(&mut req)
            } else {
                health::inspect(&req)
            };
            checked.map(|checks| Summary {
                #[cfg(target_os = "android")]
                advice: minecraft::launch::android_advice::Advice::read(
                    &req.instance,
                    !matches!(req.loader, minecraft::Loader::Vanilla),
                    req.game.render_percent.unwrap_or(100),
                ),
                checks,
                mods: diagnostics::audit(
                    &req.content.join("game/mods"),
                    req.loader,
                    &req.version,
                    req.loader_build.as_deref(),
                ),
                failed: history::last_failure(&req.instance),
            })
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.repairing.remove(&content);
                if view.detail.instance == Some(id)
                    && matches!(view.detail.health, Some(State::Running(_)))
                {
                    view.detail.health = Some(match result {
                        Ok(summary) => State::Ready(Box::new(summary)),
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

    pub(super) fn health_panel(&self, id: ItemId, spacious: bool, cx: &Context<Self>) -> Div {
        let busy = self.instance_busy(id);
        let mut panel = self.workspace_panel(cx).child(
            row()
                .justify_between()
                .child(TEXT_H3.apply(div().child(tr!("实例健康检查"))))
                .child(
                    Button::new(
                        "check-instance",
                        if self.detail.health.is_some() {
                            tr!("重新检查")
                        } else {
                            tr!("检查实例")
                        },
                    )
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, _, cx| view.check_health(id, false, cx))),
                ),
        );
        let Some(state) = &self.detail.health else {
            if spacious {
                let scope = [
                    (
                        IconName::Cpu,
                        tr!("JVM 检查"),
                        tr!("核对 Java 运行时与游戏版本是否匹配"),
                    ),
                    (
                        IconName::Package,
                        tr!("游戏与依赖"),
                        tr!("检查游戏文件和依赖库是否完整"),
                    ),
                    (
                        IconName::Layers2,
                        tr!("游戏资源"),
                        tr!("核对资源索引和本地资源文件"),
                    ),
                    (
                        IconName::Monitor,
                        tr!("图形配置"),
                        tr!("预览启动时选用的图形 API 和驱动"),
                    ),
                    (
                        IconName::Puzzle,
                        tr!("模组依赖检查"),
                        tr!("查找缺失或不兼容的模组依赖"),
                    ),
                    (
                        IconName::ScrollText,
                        tr!("最近一次异常退出"),
                        tr!("查找可供排查的启动记录"),
                    ),
                ];
                return panel.child(column().gap_0().children(scope.into_iter().map(
                    |(glyph, label, hint)| {
                        row()
                            .border_t(STROKE_DIVIDER)
                            .border_color(palette(cx).border)
                            .py(SPACE_S3)
                            .child(div().text_color(palette(cx).accent).child(icon(glyph)))
                            .child(
                                column()
                                    .gap(SPACE_S1)
                                    .flex_1()
                                    .child(TEXT_LABEL.apply(div().child(label)))
                                    .child(TEXT_DETAIL.apply(muted(hint, cx))),
                            )
                    },
                )));
            }
            return panel.child(TEXT_CAPTION.apply(muted(
                tr!("检查 Java、游戏文件、模组和图形配置，查看最近的异常退出。"),
                cx,
            )));
        };
        let repair=Button::new("repair-instance",tr!("修复并复检")).tile().variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(busy)).on_click(cx.listener(move |view,_,win,cx|{
                view.confirm(tr!("文件与运行时修复"),tr!("按当前设置补齐 Java、游戏文件、资源与加载器，再检查一次。不会启动游戏或更改模组。").into(),Vec::new(),tr!("修复并复检"),ButtonVariant::Primary,win,cx,move|v,_,cx|v.check_health(id,true,cx));
            }));
        let settings = Button::new("health-settings", tr!("实例设置"))
            .tile()
            .variant(ButtonVariant::Outline)
            .on_click(
                cx.listener(|view, _, win, cx| view.set_detail_tab(DetailTab::Settings, win, cx)),
            );
        let summary = match state {
            State::Running(repair) => {
                return panel.child(crate::design_system::loading_indicator(
                    "instance-checking",
                    if *repair {
                        tr!("正在修复并复检")
                    } else {
                        tr!("正在检查实例")
                    },
                    cx,
                ));
            }
            State::Error(error) => {
                return panel
                    .child(muted(error.clone(), cx))
                    .child(row().flex_wrap().child(settings).child(repair));
            }
            State::Ready(summary) => summary,
        };
        let checks = &summary.checks;
        let entry = |name: &'static str, tone: StatusTone, details: String| {
            column()
                .gap(SPACE_S1)
                .border_t(STROKE_DIVIDER)
                .border_color(palette(cx).border)
                .pt(SPACE_S2)
                .child(status(name, tone, cx))
                .child(TEXT_CAPTION.apply(muted(details, cx)))
        };
        let check = |name, result: Result<String, &anyhow::Error>| match result {
            Ok(text) => entry(name, StatusTone::Success, text),
            Err(e) => entry(name, StatusTone::Danger, format!("{e:#}")),
        };
        panel = panel.child(check(tr!("JVM 检查"), checks.java.as_ref().cloned()));
        for (name, files) in [
            (tr!("游戏与依赖"), &checks.files),
            (tr!("游戏资源"), &checks.assets),
        ] {
            panel = panel.child(check(
                name,
                files.as_ref().map(|n| tr_format!("已核对 {} 个文件", n)),
            ));
        }
        panel = panel
            .child(match &checks.graphics {
                Ok(g) => entry(
                    tr!("图形配置"),
                    if g.warning {
                        StatusTone::Warning
                    } else {
                        StatusTone::Neutral
                    },
                    std::iter::once(g.route.as_str())
                        .chain(g.details.iter().map(String::as_str))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                Err(e) => entry(tr!("图形配置"), StatusTone::Warning, format!("{e:#}")),
            })
            .child(TEXT_CAPTION.apply(muted(
                tr!("图形预检仅显示启动时的选择，实际驱动以游戏日志为准。"),
                cx,
            )));
        let mut actions = row().flex_wrap().child(settings);
        if checks.java.is_err() || checks.files.is_err() || checks.assets.is_err() {
            actions = actions.child(repair);
        }
        panel = panel.child(actions).child(match &summary.mods {
            Ok(a) => entry(
                tr!("模组依赖检查"),
                if a.findings.is_empty() {
                    StatusTone::Success
                } else {
                    StatusTone::Warning
                },
                tr_format!("已检查 {} 个文件 - {} 条提示", a.checked, a.findings.len()),
            ),
            Err(e) => entry(tr!("模组依赖检查"), StatusTone::Danger, e.to_string()),
        });
        if summary.mods.as_ref().is_ok_and(|a| !a.findings.is_empty()) {
            panel = panel.child(
                row().child(
                    Button::new("health-mods", tr!("检查依赖"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(move |v, _, win, cx| v.open_mod_audit(id, win, cx))),
                ),
            );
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
        match &summary.failed {
            Ok(Some((record, when))) => {
                let record = *record;
                panel.child(
                    row()
                        .justify_between()
                        .child(entry(
                            tr!("最近一次异常退出"),
                            StatusTone::Warning,
                            when.clone(),
                        ))
                        .child(
                            Button::new("health-logs", tr!("查看记录"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(move |view, _, win, cx| {
                                    view.set_detail_tab(DetailTab::Logs, win, cx);
                                    view.detail.logs.select_record(record);
                                })),
                        ),
                )
            }
            Ok(None) => panel.child(TEXT_CAPTION.apply(muted(tr!("未发现异常退出记录"), cx))),
            Err(e) => panel.child(entry(
                tr!("最近一次异常退出"),
                StatusTone::Warning,
                e.to_string(),
            )),
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/instance_health.rs"]
mod tests;
