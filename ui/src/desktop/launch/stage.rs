//! A single session drives the scene, detail sheet and six launch stages.
use super::*;
use crate::design_system::{
    Continuous, Curve, IconName, loading_spinner, palette, progress_fill, scrollable, sized_icon,
};
use crate::desktop::{
    staging::{fit_title, stage_panel, units},
    widgets::{column, muted, row},
};
use crate::minecraft::settings::MemoryMode;
use bamboo_ui_home::{layout::Layout, motion::rise};
use gpui_kit::{
    Animation, AnimationExt as _, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px, relative,
};

#[derive(Default)]
pub(super) struct LaunchDisplay {
    record: Option<uuid::Uuid>,
    open: bool,
    amount: f32,
    from: f32,
    since: Option<Instant>,
    scroll: ScrollHandle,
}

impl LaunchDisplay {
    fn advance(&mut self, now: Instant, snap: bool) -> bool {
        let target = if self.open { 1. } else { 0. };
        if self.amount == target {
            self.since = None;
            return false;
        }
        let start = *self.since.get_or_insert_with(|| {
            self.from = self.amount;
            now
        });
        let t = now.saturating_duration_since(start).as_secs_f32() / 0.42;
        if snap || t >= 1. {
            self.amount = target;
            self.since = None;
            return false;
        }
        self.amount = self.from + (target - self.from) * rise(t);
        true
    }
}

fn detail(s: &LaunchSession, phase: Phase) -> String {
    let index = phase as usize;
    if let Some(result) = &s.completed[index] {
        return result.detail().to_owned();
    }
    if s.phase != Some(phase) {
        return String::new();
    }
    if let Some(repair) = &s.repair[index] {
        return repair.file.clone();
    }
    if let Some(check) = &s.checked {
        return check.file.clone().unwrap_or_else(|| check.label());
    }
    s.label().to_owned()
}

fn fraction(s: &LaunchSession) -> Option<f32> {
    let phase = s.phase?;
    let portion = if let Some(repair) = &s.repair[phase as usize] {
        repair
            .total
            .filter(|n| *n != 0)
            .map(|total| repair.bytes as f32 / total as f32)
    } else if phase == Phase::Java {
        s.java_progress
            .as_ref()
            .and_then(|progress| progress.fraction())
    } else {
        let check = s.checked.as_ref()?;
        check
            .total
            .filter(|n| *n != 0)
            .map(|total| check.count as f32 / total as f32)
    };
    portion.map(|f| f.clamp(0., 1.))
}

impl AppShell {
    pub(in crate::desktop) fn launch_disclosure(&self) -> f32 {
        self.game_launch.display.amount
    }

    pub(in crate::desktop) fn update_launch_display(
        &mut self,
        window: &mut Window,
        cx: &Context<Self>,
    ) {
        let Route::Launch(id) = self.route else {
            return;
        };
        let Some(s) = self.game_launch.sessions.get(&id) else {
            return;
        };
        let d = &mut self.game_launch.display;
        if d.record != Some(s.record_id) {
            *d = LaunchDisplay {
                record: Some(s.record_id),
                ..Default::default()
            };
        }
        if s.state == LaunchState::Failed {
            d.open = true;
        }
        if d.advance(Instant::now(), cx.reduce_motion()) {
            window.request_animation_frame();
        }
    }

    pub(in crate::desktop) fn launch_stage(
        &self,
        id: ItemId,
        layout: Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(instance) = self.library.instance(id) else {
            return div();
        };
        let Some(session) = self.game_launch.session(id) else {
            return div();
        };
        let d = &self.game_launch.display;
        let c = palette(cx);
        let failed = session.state == LaunchState::Failed;
        let active = session.state == LaunchState::Preparing;
        let focus = session.phase.unwrap_or(Phase::Java) as usize;
        let accent = if failed { c.danger } else { c.accent };
        let gap = layout.inset;
        let width = (layout.width - gap * 2.) / layout.scale;
        let height = (layout.height - layout.header) / layout.scale;
        let enter = self.entry(cx);
        let game = instance.options.resolve(&self.game_settings.saved.game);
        let memory = match game.memory.mode {
            MemoryMode::Auto => tr!("自动内存").to_owned(),
            MemoryMode::Manual => format!("{} MiB", game.memory.limit_mib),
        };
        let mut line = vec![instance.loader.label().to_owned()];
        if let Some(build) = &instance.build {
            line[0].push_str(&format!(" {build}"));
        }
        if instance.name != format!("Minecraft {}", instance.version) {
            line.push(instance.version.clone());
        }
        if let Some(java) = instance.required_java() {
            line.push(format!("Java {java}"));
        }
        line.push(memory);
        let summary = if failed {
            tr_format!("停在第 {} 步 · {}", focus + 1, phase_name(PHASES[focus]))
        } else {
            line.join(" · ")
        };
        let toggle = Button::labeled_icon(
            "launch-show-details",
            if d.open {
                tr!("收起详情")
            } else {
                tr!("详情")
            },
            IconName::ListChecks,
        )
        .fill_height(px(46.))
        .min_width(px(92.))
        .selected(d.open)
        .on_click(cx.listener(|view, _, _, cx| {
            let d = &mut view.game_launch.display;
            d.open = !d.open;
            d.since = None;
            cx.notify();
        }));
        let actions = Dispatch::new(cx, Self::launch_action);
        let controls = row()
            .flex_shrink_0()
            .gap(SPACE_S2)
            .when(!failed, |r| r.child(toggle))
            .when(active && session.control.is_some(), |r| {
                r.child(
                    Button::labeled_icon("cancel-launch", tr!("取消"), IconName::X)
                        .fill_height(px(46.))
                        .min_width(px(92.))
                        .on_click(actions.click(Action::Cancel(id))),
                )
            })
            .when(!active || session.control.is_none(), |r| {
                r.child(
                    Button::labeled_icon("back-launch", tr!("返回"), IconName::ArrowLeft)
                        .fill_height(px(46.))
                        .min_width(px(92.))
                        .on_click(actions.click(Action::Back(id))),
                )
            })
            .when(failed && !self.launch_blocked(id), |r| {
                r.child(
                    Button::labeled_icon("retry-launch", tr!("重试"), IconName::RefreshCw)
                        .fill_height(px(46.))
                        .min_width(px(92.))
                        .variant(ButtonVariant::Primary)
                        .on_click(actions.click(Action::Retry(
                            id,
                            session.origin,
                            session.overrides.clone(),
                        ))),
                )
            });
        let title = column()
            .flex_1()
            .min_w_0()
            .gap_0()
            .child(div().text_color(accent).child(if failed {
                tr!("没能启动")
            } else {
                if active {
                    tr!("正在启动")
                } else {
                    session.label()
                }
            }))
            .child(fit_title(
                &instance.name,
                width - 340.,
                if height < 650. { 58. } else { 76. },
                window,
                cx,
            ))
            .child(muted(summary, cx).truncate());
        let names = [
            tr!("JVM 检查"),
            tr!("游戏文件"),
            tr!("游戏资源"),
            tr!("图形兼容"),
            tr!("同步语言"),
            tr!("启动进程"),
        ];
        let progress =
            row()
                .items_start()
                .gap(SPACE_S2)
                .children(PHASES.into_iter().enumerate().map(|(i, phase)| {
                    let current = i == focus;
                    let done = session.completed[i].is_some() && !(current && failed);
                    let fill = if current && failed {
                        c.danger
                    } else {
                        c.accent
                    };
                    let value = if done || current && failed {
                        1.
                    } else if current {
                        fraction(session).unwrap_or(0.)
                    } else {
                        0.
                    };
                    let pulse = current
                        && active
                        && !done
                        && fraction(session).is_none()
                        && !cx.reduce_motion();
                    let bar = div()
                        .relative()
                        .w_full()
                        .h(units(10.))
                        .rounded_full()
                        .bg(c.text.opacity(0.17))
                        .child(progress_fill(("launch-phase", i).into(), value, fill))
                        .when(pulse, |bar| {
                            let segment = div()
                                .absolute()
                                .top_0()
                                .h_full()
                                .w(relative(0.3))
                                .rounded_full()
                                .bg(fill)
                                .with_animation(
                                    ("launch-sweep", i),
                                    Animation::new(Duration::from_millis(1600)).repeat(),
                                    |band, t| {
                                        let wave = (t * std::f32::consts::TAU).cos();
                                        band.left(relative(0.35 * (1. - wave)))
                                    },
                                );
                            bar.child(segment)
                        });
                    let info = row()
                        .gap(SPACE_S1)
                        .text_size(units(14.))
                        .text_color(if current && failed {
                            c.danger
                        } else if current || done {
                            c.text
                        } else {
                            c.text_muted
                        })
                        .when(done, |r| r.child(sized_icon(IconName::Check, ICON_SMALL)))
                        .when(current && failed, |r| {
                            r.child(sized_icon(IconName::CircleX, ICON_SMALL))
                        })
                        .when(current && active && !done, |r| {
                            r.child(loading_spinner(ICON_SMALL, cx))
                        })
                        .child(names[i])
                        .when(current && !done && !failed, |r| {
                            let text = session
                                .checked
                                .as_ref()
                                .map(FileCheck::label)
                                .unwrap_or_else(|| detail(session, phase));
                            r.child(TEXT_CAPTION.apply(muted(text, cx).min_w_0().truncate()))
                        });
                    column()
                        .flex_1()
                        .min_w_0()
                        .flex_grow(if current { 2.4 } else { 1. })
                        .gap(SPACE_S3)
                        .child(bar)
                        .child(info)
                }));
        let footer = column()
            .absolute()
            .left(px(gap))
            .right(px(gap))
            .bottom(units(32. - 18. * (1. - enter)))
            .opacity(enter)
            .gap(SPACE_S6)
            .child(row().items_end().child(title).child(controls))
            .child(progress);
        div()
            .size_full()
            .relative()
            .child(footer)
            .when(d.amount > 0., |body| {
                let sheet = self.launch_sheet(id, session, cx);
                body.child(
                    stage_panel(cx)
                        .bg(c.surface)
                        .absolute()
                        .right(px(gap - 32. * layout.scale * (1. - d.amount)))
                        .top(units(16.))
                        .w(units(440.))
                        .max_h(units(height - 236.))
                        .opacity(d.amount)
                        .overflow_hidden()
                        .child(
                            scrollable("launch-inspector", &d.scroll, sheet)
                                .max_h(units(height - 240.)),
                        ),
                )
            })
    }

    fn launch_sheet(&self, id: ItemId, s: &LaunchSession, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let dispatch = Dispatch::new(cx, Self::launch_action);
        let origin = if matches!(s.origin, Route::Detail(_)) {
            self.detail.origin
        } else {
            s.origin
        };
        let record = s.record_id;
        let logs = Button::labeled_icon("launch-history", tr!("启动日志"), IconName::ScrollText)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.launch_action(Action::Logs(id, origin, record), window, cx);
                view.detail.logs.select_output(record);
            }));
        let panel = column().p(units(20.)).gap(SPACE_S3);
        if let Some(error) = &s.error {
            let copy = self
                .library
                .instance(id)
                .and_then(|item| item.directory.as_deref())
                .map(|path| {
                    Button::labeled_icon("launch-copy-log", tr!("复制日志路径"), IconName::Copy)
                        .on_click(dispatch.click(Action::CopyLog(launch::log_path(path))))
                });
            return panel
                .child(
                    row()
                        .text_color(c.danger)
                        .child(sized_icon(IconName::CircleX, ICON_MEDIUM))
                        .child(TEXT_H3.apply(div().child(tr!("游戏启动失败")))),
                )
                .child(
                    div()
                        .id("launch-problem")
                        .role(Role::Alert)
                        .p(SPACE_S3)
                        .bg(c.surface_raised)
                        .g2(Curve::Control)
                        .child(error.clone()),
                )
                .child(
                    row()
                        .flex_wrap()
                        .gap(SPACE_S2)
                        .child(
                            Button::new("launch-diagnosis", tr!("查看故障分析"))
                                .on_click(dispatch.click(Action::Logs(id, origin, s.record_id))),
                        )
                        .child(logs)
                        .children(copy)
                        .child(
                            Button::new("launch-accounts", tr!("账户管理"))
                                .on_click(dispatch.click(Action::Accounts)),
                        ),
                );
        }
        let steps = column()
            .gap_0()
            .children(PHASES.into_iter().enumerate().map(|(i, phase)| {
                let current = s.phase == Some(phase) && s.completed[i].is_none();
                let done = s.completed[i].is_some();
                let label = if current {
                    fraction(s).map(|n| format!("{:.0}%", n * 100.))
                } else {
                    s.phase_started[i].zip(s.completed_at[i]).map(|(from, to)| {
                        let seconds = to.saturating_duration_since(from).as_secs_f32();
                        if seconds < 0.1 {
                            return "< 0.1 s".to_owned();
                        }
                        tr_format!("{} 秒", format!("{seconds:.1}"))
                    })
                };
                let text = detail(s, phase);
                row()
                    .p(SPACE_S2)
                    .gap(SPACE_S3)
                    .when(current, |r| r.bg(c.surface_selected).g2(Curve::Control))
                    .child(
                        div()
                            .w(ICON_SMALL)
                            .text_color(c.accent)
                            .when(current, |d| d.child(loading_spinner(ICON_SMALL, cx)))
                            .when(done, |d| d.child(sized_icon(IconName::Check, ICON_SMALL))),
                    )
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .gap_0()
                            .child(phase_name(phase))
                            .when(!text.is_empty(), |d| {
                                d.child(TEXT_CAPTION.apply(muted(text, cx).truncate()))
                            }),
                    )
                    .children(label)
            }));
        let item = |label: &'static str, value: String| {
            row()
                .justify_between()
                .child(muted(label, cx))
                .child(div().min_w_0().truncate().child(value))
        };
        panel
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(units(20.))
                            .child(tr!("启动详情")),
                    )
                    .child(logs),
            )
            .child(steps)
            .child(crate::design_system::Divider::Inline)
            .child(item("Java", s.java.clone()))
            .child(item(
                tr!("检查方式"),
                if s.integrity {
                    tr!("大小与校验值")
                } else {
                    tr!("大小")
                }
                .into(),
            ))
            .child(item(
                tr!("渲染器"),
                s.graphics
                    .first()
                    .cloned()
                    .or_else(|| {
                        s.completed[Phase::Graphics as usize]
                            .as_ref()
                            .map(|r| r.detail().to_string())
                    })
                    .unwrap_or_else(|| tr!("等待检查").into()),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_reverses_from_visible_position_and_respects_reduced_motion() {
        let mut sheet = LaunchDisplay {
            open: true,
            ..Default::default()
        };
        let now = Instant::now();
        assert!(sheet.advance(now, false));
        let mid = now + Duration::from_millis(90);
        assert!(sheet.advance(mid, false));
        let visible = sheet.amount;
        assert!(visible > 0. && visible < 1.);
        sheet.open = false;
        sheet.since = None;
        assert!(sheet.advance(mid, false));
        assert_eq!(sheet.amount, visible);
        assert!(!sheet.advance(mid, true));
        assert_eq!(sheet.amount, 0.);
    }
}
