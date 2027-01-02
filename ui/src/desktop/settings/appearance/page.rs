use gpui_kit::{
    AnyElement, AppContext as _, Context, IntoElement, ParentElement as _, Styled as _, Window, div,
};

use super::{AppShell, ColorDialog, InputState, PALETTES};
use crate::design_system::{Button, ButtonVariant, FormDialog, text_field, tokens::*};
use crate::desktop::widgets::{column, focus_text_or_container, row};
use bamboo_ui_widgets::settings::color_chip;

impl AppShell {
    pub(crate) fn appearance_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.appearance.color_dialog.as_ref()?;
        let owner = cx.weak_entity();
        let body = column().w_full().child(self.accent_preview(dialog, cx));
        let body = body
            .child(text_field(
                "custom-accent-hex",
                tr!("十六进制颜色"),
                &dialog.input,
                dialog.error.then(|| tr!("请输入 #RRGGBB 格式的颜色。")),
                cx,
            ))
            .child(
                row()
                    .justify_end()
                    .child(
                        Button::new("cancel-accent", tr!("取消"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.close_accent_dialog(window, cx)
                            })),
                    )
                    .child(
                        Button::new("apply-accent", tr!("应用"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.apply_accent(window, cx)),
                            ),
                    ),
            );
        let sheet = FormDialog::new(tr!("自定义颜色"), &dialog.focus);
        let sheet = {
            // The raw seed can differ from both contrast-adjusted theme samples.
            let seed = parse_accent(&dialog.input.read(cx).value());
            sheet.trailing(
                div()
                    .size(ui_length(METRIC_COLOR_SAMPLE))
                    .children(seed.map(color_chip)),
            )
        };

        Some(
            sheet
                .render(
                    body,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| view.close_accent_dialog(window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }

    pub(in crate::desktop) fn has_appearance_dialog(&self) -> bool {
        self.appearance.color_dialog.is_some()
    }

    pub(in crate::desktop) fn close_appearance_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_appearance_dialog() {
            return false;
        }

        self.close_accent_dialog(window, cx);
        true
    }

    pub(super) fn open_accent_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seed = self.appearance.saved.accent.unwrap_or(PALETTES[0].0);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(format!("#{seed:06X}")));
        let focus = cx.focus_handle().tab_stop(false);

        cx.subscribe_in(&input, window, |view, input, event, window, cx| {
            use crate::design_system::InputEvent;
            let Some(dialog) = view.appearance.color_dialog.as_mut() else {
                return;
            };
            if &dialog.input != input {
                return;
            }

            match event {
                InputEvent::Change => {
                    dialog.error = false;
                    cx.notify();
                }
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } => view.apply_accent(window, cx),
                _ => {}
            }
        })
        .detach();

        focus_text_or_container(&input, &focus, window, cx);
        if !window.last_input_was_touch() {
            input.update(cx, |input, cx| input.select_all(window, cx));
        }

        self.appearance.color_dialog = Some(ColorDialog {
            focus,
            input,
            error: false,
        });
        cx.notify();
    }

    fn close_accent_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance.color_dialog = None;
        self.appearance.color_trigger.focus(window, cx);
        cx.notify();
    }

    fn apply_accent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.appearance.color_dialog.as_mut() else {
            return;
        };

        let value = dialog.input.read(cx).value();
        let Some(seed) = parse_accent(&value) else {
            dialog.error = true;
            focus_text_or_container(&dialog.input, &dialog.focus, window, cx);
            cx.notify();
            return;
        };

        if !accent_changed(self.appearance.saved.accent, seed) {
            self.close_accent_dialog(window, cx);
            return;
        }
        #[cfg(target_os = "android")]
        if window.last_input_was_touch() && bamboo_design::android::launcher(cx) {
            self.appearance.custom_ticks.tick(cx);
        }
        self.appearance.saved.accent = (seed != PALETTES[0].0).then_some(seed);
        self.apply_theme(window, cx);
        self.close_accent_dialog(window, cx);
        self.save_appearance(cx);
    }
}

pub(super) fn accent_changed(previous: Option<u32>, seed: u32) -> bool {
    previous.unwrap_or(PALETTES[0].0) != seed
}

pub(super) fn parse_accent(value: &str) -> Option<u32> {
    let hex = value.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }

    u32::from_str_radix(hex, 16).ok()
}
