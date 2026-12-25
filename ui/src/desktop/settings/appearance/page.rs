use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, IntoElement, ParentElement as _, Styled as _,
    Window, div, rgb,
};

use super::{AppShell, ColorDialog, InputState, PALETTES};
use crate::design_system::{Button, ButtonVariant, FormDialog, text_field, tokens::*};
use crate::desktop::widgets::{column, focus_text_on_desktop, row};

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
        let focus = cx.focus_handle();
        #[cfg(not(target_os = "android"))]
        let focus = focus.tab_stop(false);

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

        focus_text_on_desktop(&input, &focus, window, cx);
        #[cfg(not(target_os = "android"))]
        input.update(cx, |input, cx| input.select_all(window, cx));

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
            #[cfg(not(target_os = "android"))]
            focus_text_on_desktop(&dialog.input, &dialog.focus, window, cx);
            cx.notify();
            return;
        };

        self.appearance.saved.accent = (seed != PALETTES[0].0).then_some(seed);
        self.apply_theme(window, cx);
        self.close_accent_dialog(window, cx);
        self.save_appearance(cx);
    }
}

pub(super) fn parse_accent(value: &str) -> Option<u32> {
    let hex = value.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }

    u32::from_str_radix(hex, 16).ok()
}

pub(super) fn color_chip(seed: u32) -> Div {
    div()
        .size(ui_length(METRIC_COLOR_SAMPLE))
        .rounded_full()
        .bg(rgb(seed))
}

pub(super) fn swatch_tick(seed: u32) -> gpui_kit::Rgba {
    let fill = rgb(seed);
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };

    let luminance = linear(fill.r) * 0.2126 + linear(fill.g) * 0.7152 + linear(fill.b) * 0.0722;
    rgb(if luminance > 0.179 {
        0x101612
    } else {
        0xffffff
    })
}
