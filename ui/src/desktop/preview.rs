use std::time::Duration;

use gpui_kit::{
    AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div,
};

use crate::design_system::tokens::{
    LAYOUT_FORM_MAX, SPACE_S2, SPACE_S3, SPACE_S4, SPACE_S6, STROKE_DIVIDER, TEXT_H2,
};
use crate::design_system::{
    self, Button, ButtonState, ButtonVariant, ControlSize, InputEvent, InputState, StatusTone,
    labeled_checkbox, localized_placeholder, progress, status, tabs, toggle,
};

pub(super) struct ComponentPreview {
    name: Entity<InputState>,
    saved_name: Option<SharedString>,
    saving: bool,
    install_preview: usize,
    preview_selected: bool,
    preview_enabled: bool,
}

impl ComponentPreview {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            let placeholder = localized_placeholder("输入名称", window, cx);
            InputState::new(window, cx).placeholder(placeholder)
        });
        cx.subscribe(&name, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            name,
            saved_name: None,
            saving: false,
            install_preview: 0,
            preview_selected: false,
            preview_enabled: true,
        }
    }

    fn save_name(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let value = self.name.read(cx).value();
        let name = value.trim();
        if self.saving || name.is_empty() || self.saved_name.as_deref() == Some(name) {
            return;
        }

        let name = SharedString::from(name.to_owned());
        self.saving = true;
        cx.notify();

        // A short in-memory preview exercises the same pending state as an async command.
        let delay = cx.background_executor().timer(Duration::from_millis(850));
        cx.spawn(async move |view, cx| {
            delay.await;
            let _ = view.update(cx, |view, cx| {
                view.saved_name = Some(name);
                view.saving = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn replace_name(&mut self, value: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.name
            .update(cx, |input, cx| input.set_value(value, window, cx));
        cx.notify();
    }
}

impl Render for ComponentPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = design_system::palette(cx);
        let value = self.name.read(cx).value();
        let has_changes = self.saved_name.as_deref() != Some(value.trim());
        let save_state = if self.saving {
            ButtonState::Loading
        } else if value.trim().is_empty() || !has_changes {
            ButtonState::Disabled
        } else {
            ButtonState::Ready
        };
        let feedback = if self.saving {
            tr!("正在保存名称…")
        } else if value.trim().is_empty() {
            tr!("输入名称后可保存。")
        } else if has_changes {
            tr!("名称尚未保存。")
        } else {
            tr!("名称已保存到本次预览。")
        };

        let profile = div()
            .flex()
            .flex_col()
            .gap(SPACE_S4)
            .child(TEXT_H2.apply(div().child(tr!("资料样例"))))
            .child(design_system::text_field(
                "preview-name",
                tr!("名称"),
                &self.name,
                None,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(SPACE_S3)
                    .child(
                        Button::new("preview-save", tr!("保存名称"))
                            .variant(ButtonVariant::Primary)
                            .size(ControlSize::Large)
                            .state(save_state)
                            .on_click(cx.listener(Self::save_name)),
                    )
                    .child(
                        Button::new("preview-restore", tr!("恢复名称"))
                            .state(ButtonState::disabled_if(
                                self.saving || self.saved_name.is_none() || !has_changes,
                            ))
                            .on_click(cx.listener(|view, _, window, cx| {
                                if let Some(value) = view.saved_name.clone() {
                                    view.replace_name(value, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("preview-clear", tr!("清空输入"))
                            .variant(ButtonVariant::Ghost)
                            .size(ControlSize::Small)
                            .state(ButtonState::disabled_if(value.is_empty()))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.replace_name(SharedString::default(), window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("preview-save-status")
                    .role(Role::Status)
                    .aria_label(feedback)
                    .text_color(colors.text_muted)
                    .child(feedback),
            );

        let saved = self
            .saved_name
            .clone()
            .unwrap_or_else(|| tr!("暂无记录").into());
        let record = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(SPACE_S3)
            .pt(SPACE_S4)
            .border_t(STROKE_DIVIDER)
            .border_color(colors.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(SPACE_S2)
                    .child(TEXT_H2.apply(div().child(tr!("样例记录"))))
                    .child(div().text_color(colors.text_muted).child(saved)),
            )
            .child(
                Button::new("preview-forget", tr!("清除记录"))
                    .variant(ButtonVariant::Danger)
                    .size(ControlSize::Small)
                    .state(ButtonState::disabled_if(
                        self.saving || self.saved_name.is_none(),
                    ))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.saved_name = None;
                        cx.notify();
                    })),
            );

        let (label, tone, fraction) = match self.install_preview {
            0 => (tr!("正在下载资源"), StatusTone::Active, 0.48),
            1 => (tr!("安装完成"), StatusTone::Success, 1.0),
            _ => (tr!("下载失败"), StatusTone::Danger, 0.48),
        };
        let install_preview = div()
            .id("gallery-install-controls")
            .flex()
            .flex_col()
            .gap(SPACE_S3)
            .pt(SPACE_S4)
            .border_t(STROKE_DIVIDER)
            .border_color(colors.border)
            .child(TEXT_H2.apply(div().child(tr!("安装状态样例"))))
            .child(tabs(
                "preview-download-tabs",
                &[tr!("进行中"), tr!("完成"), tr!("失败")],
                self.install_preview,
                cx.listener(|view, index: &usize, _, cx| {
                    view.install_preview = *index;
                    cx.notify();
                }),
                cx,
            ))
            .child(status(label, tone, cx))
            .child(progress(
                "preview-download-progress",
                tr!("样例下载进度"),
                fraction,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACE_S3)
                    .child(labeled_checkbox(
                        "preview-select-mod",
                        tr!("选择样例模组"),
                        self.preview_selected,
                        false,
                        cx.listener(|view, selected: &bool, _, cx| {
                            view.preview_selected = *selected;
                            cx.notify();
                        }),
                    ))
                    .child(toggle(
                        "preview-toggle-mod",
                        tr!("启用样例模组"),
                        self.preview_enabled,
                        false,
                        cx.listener(|view, enabled: &bool, _, cx| {
                            view.preview_enabled = *enabled;
                            cx.notify();
                        }),
                    )),
            );

        div()
            .max_w(LAYOUT_FORM_MAX)
            .flex()
            .flex_col()
            .gap(SPACE_S6)
            .child(profile)
            .child(record)
            .child(install_preview)
    }
}
