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
    fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.since = None;
        }
    }

    /// The inspector only borrows space from the caption on short or narrow screens.
    fn caption(&self, compact: bool, height: f32) -> (f32, f32) {
        let expanded = if height < 650. { 58. } else { 76. };
        let visible = if compact { 1. - self.amount } else { 1. };
        let minimum = f32::from(BUTTON_MEDIUM);
        (minimum + (expanded - minimum) * visible, visible)
    }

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
        let elapsed = now.saturating_duration_since(start);
        let t = elapsed.as_secs_f32() / MOTION_PAGE_SLIDE.as_secs_f32();
        if snap || t >= 1. {
            self.amount = target;
            self.since = None;
            return false;
        }
        self.amount = self.from + (target - self.from) * rise(t);
        true
    }
}

impl AppShell {
    pub(in crate::desktop) fn launch_inspector_width(width: f32) -> f32 {
        (width * 0.58).clamp(320., 440.).min(width.max(1.))
    }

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
            d.set_open(true);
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
        let retryable = failed || session.state == LaunchState::Cancelled;
        let active = session.state == LaunchState::Preparing;
        let focus = session.phase.unwrap_or(Phase::Java) as usize;
        let accent = if failed { c.danger } else { c.text_muted };
        let gap = layout.inset;
        let width = (layout.width - gap * 2.) / layout.scale;
        let height = (layout.height - layout.header) / layout.scale;
        let compact = height < 500. || width < 980.;
        let (title_height, visible) = d.caption(compact, height);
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
        .fill_height(METRIC_PANEL_ROW)
        .min_width(METRIC_LAUNCH_ACTION)
        .selected(d.open)
        .on_click(cx.listener(|view, _, _, cx| {
            let d = &mut view.game_launch.display;
            d.set_open(!d.open);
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
                        .fill_height(METRIC_PANEL_ROW)
                        .min_width(METRIC_LAUNCH_ACTION)
                        .on_click(actions.click(Action::Cancel(id))),
                )
            })
            // The sidebar is away here, so leaving never depends on the launch state.
            .child(
                Button::labeled_icon("back-launch", tr!("返回"), IconName::ArrowLeft)
                    .fill_height(METRIC_PANEL_ROW)
                    .min_width(METRIC_LAUNCH_ACTION)
                    .on_click(actions.click(Action::Back(id))),
            )
            .when(retryable && !self.launch_blocked(id), |r| {
                r.child(
                    Button::labeled_icon("retry-launch", tr!("重试"), IconName::RefreshCw)
                        .fill_height(METRIC_PANEL_ROW)
                        .min_width(METRIC_LAUNCH_ACTION)
                        .variant(ButtonVariant::Primary)
                        .on_click(actions.click(Action::Retry(
                            id,
                            session.origin,
                            session.overrides.clone(),
                        ))),
                )
            });
        let heading = if failed {
            tr!("没能启动")
        } else if active {
            tr!("正在启动")
        } else {
            session.label()
        };
        let caption_line = |line: Div| {
            line.when(compact, |line| {
                line.h(window.line_height() * visible)
                    .opacity(visible)
                    .overflow_hidden()
            })
        };
        let title = column()
            .flex_1()
            .min_w_0()
            .gap_0()
            .when(visible > 0., |title| {
                title.child(caption_line(
                    row()
                        .gap(SPACE_S2)
                        .child(div().flex_shrink_0().text_color(accent).child(heading))
                        .when(active, |line| {
                            let text = session.current_step();
                            line.child(TEXT_CAPTION.apply(muted(text, cx).min_w_0().truncate()))
                        }),
                ))
            })
            .child(fit_title(
                &instance.name,
                width - 340.,
                title_height,
                window,
                cx,
            ))
            .when(visible > 0., |title| {
                title.child(caption_line(muted(summary, cx).truncate()))
            });
        let names = [
            tr!("JVM 检查"),
            tr!("游戏文件"),
            tr!("游戏资源"),
            tr!("图形兼容"),
            tr!("同步语言"),
            tr!("启动进程"),
        ];
        let fraction = session.phase_fraction();
        let progress =
            row()
                .items_start()
                .gap(SPACE_S2)
                .children(names.into_iter().enumerate().map(|(i, name)| {
                    let current = i == focus;
                    let done = session.completed[i].is_some() && !(current && failed);
                    let skipped = matches!(session.completed[i], Some(CheckResult::Skipped(_)));
                    let fill = if current && failed {
                        c.danger
                    } else if skipped {
                        c.text_muted
                    } else {
                        c.accent
                    };
                    let value = if done || current && failed {
                        1.
                    } else if current {
                        fraction.unwrap_or(0.)
                    } else {
                        0.
                    };
                    let pulse =
                        current && active && !done && fraction.is_none() && !cx.reduce_motion();
                    let bar = div()
                        .relative()
                        .w_full()
                        .h(ui_length(METRIC_METER_PROGRESS))
                        .bg(c.text.opacity(0.17))
                        .g2(Curve::Pill)
                        .child(progress_fill(("launch-phase", i).into(), value, fill))
                        .when(pulse, |bar| {
                            let segment = div()
                                .absolute()
                                .top_0()
                                .h_full()
                                .w(relative(0.3))
                                .bg(fill)
                                .g2(Curve::Pill)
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
                    // Keep the six tracks and their labels still as the active step changes.
                    // The variable-length step detail lives beside the heading.
                    let info = row()
                        .w_full()
                        .min_w_0()
                        .gap(SPACE_S1)
                        .text_size(ui_length(TEXT_BODY.size))
                        .text_color(if current && failed {
                            c.danger
                        } else if current || done {
                            c.text
                        } else {
                            c.text_muted
                        })
                        .when(done, |r| {
                            let marker = if skipped {
                                IconName::Minus
                            } else {
                                IconName::Check
                            };
                            r.child(sized_icon(marker, ICON_SMALL))
                        })
                        .when(current && failed, |r| {
                            r.child(sized_icon(IconName::CircleX, ICON_SMALL))
                        })
                        .when(current && active && !done, |r| {
                            r.child(loading_spinner(ICON_SMALL, cx))
                        })
                        .when(!done && !(current && (active || failed)), |r| {
                            r.child(div().flex_none().size(ICON_SMALL))
                        })
                        .child(div().flex_1().min_w_0().overflow_hidden().child(name));
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(if compact { SPACE_S1 } else { SPACE_S3 })
                        .child(bar)
                        .child(info)
                }));
        let footer = column()
            .gap(if compact { SPACE_S2 } else { SPACE_S6 })
            .opacity(enter)
            .child(row().items_end().child(title).child(controls))
            .child(progress);

        // The inspector shares the remaining safe height with the six stages. Keeping the
        // controls in normal flow also handles an English phase name wrapping to two lines.
        let bottom = if compact { 12. } else { 32. };
        column()
            .size_full()
            .max_h(px((layout.height - layout.header).max(1.)))
            .px(px(gap))
            .pt(ui_length(if compact { SPACE_S2 } else { SPACE_S4 }))
            .pb(units(bottom * (0.44 + 0.56 * enter)))
            .gap(SPACE_S2)
            .justify_end()
            .when(d.amount > 0., |page| {
                page.child(
                    stage_panel(cx)
                        .relative()
                        .left(units(32. * (1. - d.amount)))
                        .ml_auto()
                        .w(units(Self::launch_inspector_width(width)))
                        .min_h_0()
                        .flex_1()
                        .opacity(d.amount)
                        .overflow_hidden()
                        .child(
                            scrollable(
                                "launch-inspector",
                                &d.scroll,
                                self.launch_sheet(id, session, cx),
                            )
                            .h_full(),
                        ),
                )
            })
            .child(footer.flex_shrink_0())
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
        let log = self
            .library
            .instance(id)
            .and_then(|item| item.directory.as_deref())
            .map(launch::log_path);
        let panel = column().p(ui_length(SPACE_S5)).gap(SPACE_S3);
        let panel = if let Some(error) = &s.error {
            let copy = log.clone().map(|path| {
                Button::labeled_icon("launch-copy-log", tr!("复制日志路径"), IconName::Copy)
                    .on_click(dispatch.click(Action::CopyLog(path)))
            });
            panel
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
                        .when(
                            self.library
                                .selected_account()
                                .is_none_or(|account| account.kind != AccountKind::Offline),
                            |r| {
                                r.child(
                                    Button::new("launch-accounts", tr!("账户管理"))
                                        .on_click(dispatch.click(Action::Accounts)),
                                )
                            },
                        ),
                )
        } else {
            panel.child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(ui_length(TEXT_H2.size))
                            .child(tr!("启动详情")),
                    )
                    .child(logs),
            )
        };
        let item = |label: &'static str, value: String| {
            row()
                .justify_between()
                .child(muted(label, cx))
                .child(div().min_w_0().truncate().child(value))
        };
        panel
            .child(s.steps(id, log.as_deref(), &dispatch, cx))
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
    fn compact_caption_follows_the_inspector_without_hiding_wide_status() {
        let mut sheet = LaunchDisplay::default();
        let closed = sheet.caption(true, 360.);
        let wide = sheet.caption(false, 820.);
        sheet.amount = 0.5;
        let middle = sheet.caption(true, 360.);
        assert_eq!(middle.1, 0.5);
        assert_eq!(sheet.caption(false, 820.), wide);

        sheet.amount = 1.;
        let open = sheet.caption(true, 360.);
        assert_eq!(open.1, 0.);
        assert_eq!(middle.0, (open.0 + closed.0) / 2.);
        assert!(open.0 < closed.0);
        assert_eq!(sheet.caption(false, 820.), wide);
    }

    #[test]
    fn failure_while_closing_reopens_from_the_visible_pose() {
        let mut sheet = LaunchDisplay {
            amount: 1.,
            ..Default::default()
        };
        let start = Instant::now();
        assert!(sheet.advance(start, false));
        let now = start + MOTION_PAGE_SLIDE / 4;
        assert!(sheet.advance(now, false));
        let visible = sheet.amount;
        sheet.set_open(true);
        assert!(sheet.advance(now, false));
        assert_eq!(sheet.amount, visible);
        sheet.set_open(true);
        assert!(!sheet.advance(now + MOTION_PAGE_SLIDE, false));
        assert_eq!(sheet.amount, 1.);
    }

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
        sheet.set_open(false);
        assert!(sheet.advance(mid, false));
        assert_eq!(sheet.amount, visible);
        assert!(!sheet.advance(mid, true));
        assert_eq!(sheet.amount, 0.);
    }
}
