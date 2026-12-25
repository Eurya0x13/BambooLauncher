use super::*;
use bamboo_instance::settings::LaunchCommands;

pub struct Form {
    pub open: Entity<bool>,
    pub before: Entity<TextareaState>,
    pub after: Entity<TextareaState>,
}

pub fn summary(value: &LaunchCommands) -> Vec<String> {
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
    pub fn new(
        value: &LaunchCommands,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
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

    pub fn value(&self, cx: &App) -> LaunchCommands {
        LaunchCommands {
            before: self.before.read(cx).value().trim().to_owned(),
            after: self.after.read(cx).value().trim().to_owned(),
        }
    }
}
