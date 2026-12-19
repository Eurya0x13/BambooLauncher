use super::*;
use crate::minecraft::settings::LaunchCommands;

pub(super) struct Form {
    open: Entity<bool>,
    before: Entity<TextareaState>,
    after: Entity<TextareaState>,
}

pub(super) fn summary(value: &LaunchCommands) -> Vec<String> {
    [
        (tr!("启动前命令"), &value.before),
        (tr!("退出后命令"), &value.after),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(label, value)| format!("{label} - {value}"))
    .collect()
}

impl Form {
    pub(super) fn new(
        value: &LaunchCommands,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let open = cx.new(|_| false);
        let mut field = |line: &String| {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 3)
                    .default_value(line.clone())
            });
            cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        };

        Self {
            open,
            before: field(&value.before),
            after: field(&value.after),
        }
    }

    pub(super) fn value(&self, cx: &App) -> LaunchCommands {
        LaunchCommands {
            before: self.before.read(cx).value().trim().to_owned(),
            after: self.after.read(cx).value().trim().to_owned(),
        }
    }

    pub(super) fn render(&self, saved: &LaunchCommands, cx: &Context<AppShell>) -> Div {
        let toggle = self.open.clone();
        let open = *self.open.read(cx);
        let enabled = !saved.is_empty();

        div()
            .child(disclosure(
                "game-automation",
                tr!("启动与退出命令"),
                tr!("在游戏启动前或退出后运行本机程序。安全启动时跳过。"),
                if enabled { tr!("已启用") } else { tr!("未启用") },
                open,
                cx.listener(move |_, _, _, cx| {
                    toggle.update(cx, |state, _| *state = !*state);
                    cx.notify();
                }),
                cx,
            ))
            .child(disclosure_body("game-automation-body", open.then(|| {
                let draft = self.value(cx);

                inset(cx)
                    .child(muted(tr!("填写程序绝对路径和参数，用双引号包住含空格的路径。留空即关闭。"), cx))
                    .child(technical_field("game-command-before", tr!("启动前命令"), &self.before, cx))
                    .child(technical_field("game-command-after", tr!("退出后命令"), &self.after, cx))
                    .child(muted(tr!("每条命令最多等待 60 秒。启动前命令失败会中止启动。退出后命令需要启动器保持打开。"), cx))
                    .children((draft != *saved).then(|| row().justify_end().child(
                        Button::new("apply-launch-commands", tr!("应用更改"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.apply_commands(window, cx)
                            }))
                    )))
                    .children(draft.validate().err().map(|e| error_label(format!("{e:#}"), cx)))
            })))
    }
}
