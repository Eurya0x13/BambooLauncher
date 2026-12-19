use super::*;
use crate::design_system::labeled_checkbox;

impl AppShell {
    pub(super) fn safe_launch_panel(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let skip = self.detail.safe_launch.unwrap_or_default();
        let blocked =
            self.launch_blocked(id) || !(skip.mods || skip.shaders || skip.resource_packs);
        let mut choices = row().flex_wrap().gap(SPACE_S3);

        for (key, label, value) in [
            ("skip-mods", tr!("模组"), skip.mods),
            ("skip-packs", tr!("资源包"), skip.resource_packs),
            ("skip-shaders", tr!("光影"), skip.shaders),
        ] {
            choices = choices.child(labeled_checkbox(
                key,
                label,
                value,
                false,
                cx.listener(move |view, checked, _, cx| {
                    if let Some(skip) = &mut view.detail.safe_launch {
                        match key {
                            "skip-mods" => skip.mods = *checked,
                            "skip-packs" => skip.resource_packs = *checked,
                            _ => skip.shaders = *checked,
                        }

                        cx.notify();
                    }
                }),
            ));
        }

        column()
            .gap(SPACE_S2)
            .child(TEXT_CAPTION.apply(muted(
                tr!("仅本次停用勾选项。使用独立目录，不载入原存档，不修改原实例的设置。"),
                cx,
            )))
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(SPACE_S2)
                    .child(choices)
                    .child(
                        Button::new("launch-safe", tr!("安全启动"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(blocked))
                            .on_click(cx.listener(move |view, _, win, cx| {
                                view.launch_configured(
                                    id,
                                    Route::Detail(id),
                                    crate::desktop::launch::Overrides {
                                        exclusions: Some(skip),
                                        ..Default::default()
                                    },
                                    win,
                                    cx,
                                )
                            })),
                    ),
            )
    }
}
