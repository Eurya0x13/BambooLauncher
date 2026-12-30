//! Interactive task fixtures. The same controls render in settings, downloads and game logs.
use super::*;
use bamboo_design::design_system::content::text::marquee_text;
use bamboo_ui_downloads::task_progress;
use bamboo_ui_widgets::{log::LogState, settings::Section};
use std::time::Duration;

pub(super) struct Tasks {
    pub visible: bool,
    busy: [bool; 3],
    known: bool,
    paused: bool,
    log: LogState,
    output: String,
    sequence: usize,
}

impl Tasks {
    pub(super) fn new() -> Self {
        let mut tasks = Self {
            visible: false,
            busy: [false; 3],
            known: true,
            paused: false,
            log: LogState::live(),
            output: String::new(),
            sequence: 0,
        };
        for _ in 0..12 {
            tasks.append("正在读取 assets/bamboo/textures/blocks/grass_block.png");
            tasks.append("资源校验完成，继续加载下一组文件。");
        }
        tasks
    }

    fn append(&mut self, text: &str) {
        if self.sequence >= 100
            && let Some(end) = self.output.find('\n')
        {
            self.output.drain(..=end);
        }
        if !self.output.is_empty() {
            self.output.push('\n');
        }
        self.sequence += 1;
        self.output
            .push_str(&format!("[{:03}/INFO] {text}", self.sequence));
    }
}

impl Gallery {
    pub(super) fn task_buttons(&self, cx: &Context<Self>) -> Div {
        let samples = [("短任务", 80), ("快速校验", 300), ("长任务", 2000)];
        let buttons = samples.into_iter().enumerate().map(|(index, (label, ms))| {
            let button =
                Button::new(("loading-sample", index), label).loading(self.tasks.busy[index]);
            let button = if index == 2 {
                button
                    .variant(ButtonVariant::Primary)
                    .loading_label("处理中…")
            } else {
                button
            };
            button.on_click(cx.listener(move |view, _, _, cx| {
                if view.tasks.busy[index] {
                    return;
                }
                view.tasks.busy[index] = true;
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(ms))
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        view.tasks.busy[index] = false;
                        view.tasks.append(&format!("{label}完成，耗时 {ms} ms"));
                        cx.notify();
                    });
                })
                .detach();
            }))
        });
        let queue =
            Button::new("toast-queue", "依次提示").on_click(cx.listener(|view, _, _, cx| {
                view.toasts.update(cx, |host, cx| {
                    host.enqueue("已加入下载队列", StatusTone::Neutral, cx);
                    host.enqueue("正在校验资源文件", StatusTone::Active, cx);
                    host.enqueue("安装完成", StatusTone::Success, cx);
                });
            }));
        let replace =
            Button::new("toast-now", "立即提示").on_click(cx.listener(|view, _, _, cx| {
                view.toasts.update(cx, |host, cx| {
                    host.show("网络已断开，任务暂停", StatusTone::Warning, cx);
                });
            }));
        self.section(IconName::Activity, "加载与提示", cx)
            .child(row().flex_wrap().children(buttons))
            .child(
                TEXT_SETTINGS_SUPPORTING
                    .apply(muted("任务分别持续 80 毫秒、300 毫秒和 2 秒。", cx)),
            )
            .child(row().flex_wrap().child(queue).child(replace))
            .child(
                TEXT_SETTINGS_SUPPORTING
                    .apply(muted("依次显示三条通知，或用新提示替换当前通知。", cx)),
            )
    }

    pub(super) fn task_progress(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let fraction = self.tasks.known.then_some(self.percent / 100.);
        let running = !self.tasks.paused;
        let meter = task_progress("task-meter", "下载进度", fraction, running, window, cx);
        let slider = square_slider(&self.slider, &self.focus, "已下载")
            .disabled(!running || fraction.is_none());
        let readout = if self.tasks.known {
            format!("{:.0} / 100 MiB", self.percent)
        } else {
            "—".into()
        };
        let settings = Section::on(palette(cx).inset_surface())
            .child(SettingRow::slider(
                "已下载",
                "拖动滑条模拟下载进度。",
                readout,
                slider,
                cx,
            ))
            .build();
        let file = marquee_text(
            "task-file",
            "Bamboo Landscapes · Autumn Forest / textures/environment/animated_clouds_2048.png",
        );
        let mode = if self.tasks.known {
            "未知总量"
        } else {
            "已知总量"
        };
        let pause = if running { "暂停" } else { "继续" };
        let actions = row()
            .flex_wrap()
            .child(
                Button::new("task-mode", mode).on_click(cx.listener(|view, _, _, cx| {
                    view.tasks.known = !view.tasks.known;
                    cx.notify();
                })),
            )
            .child(
                Button::new("task-pause", pause).on_click(cx.listener(|view, _, _, cx| {
                    view.tasks.paused = !view.tasks.paused;
                    cx.notify();
                })),
            );
        self.section(IconName::Download, "下载任务", cx)
            .min_w_0()
            .child(TEXT_BODY.apply(div().w_full().min_w_0().child(file)))
            .child(meter)
            .child(settings)
            .child(actions)
    }

    pub(super) fn task_log(&self, compact: bool, cx: &Context<Self>) -> Div {
        let append =
            Button::new("log-append", "追加记录").on_click(cx.listener(|view, _, _, cx| {
                view.tasks.append("正在加载云杉山谷，已完成数据检查。");
                cx.notify();
            }));
        let long = Button::new("log-long", "追加长行").on_click(cx.listener(|view, _, _, cx| {
            let paths = "assets/bamboo/textures/environment/clouds.png ".repeat(64);
            view.tasks.append(&format!("{paths}长行结束"));
            cx.notify();
        }));
        let end = Button::new("log-end", "回到底部").on_click(cx.listener(|view, _, _, cx| {
            view.tasks.log.reset();
            cx.notify();
        }));
        let log = self
            .tasks
            .log
            .view("gallery-log", &self.tasks.output, compact, cx);
        self.section(IconName::ScrollText, "运行日志", cx)
            .child(row().flex_wrap().child(append).child(long).child(end))
            .child(log.h(ui_length(BUTTON_LIST_ROW * 5.)))
            .child(TEXT_SETTINGS_FOOTNOTE.apply(muted(
                "拖选文字后复制。向上滚动暂停跟随，回到底部显示最新记录。",
                cx,
            )))
    }
}
