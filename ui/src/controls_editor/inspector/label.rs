use super::*;
use crate::design_system::{FormDialog, InputEvent, InputState, text_field};
use bamboo_ui_widgets::focus_text_or_container;
use gpui_kit::{AnyElement, AppContext as _, Entity, FocusHandle, IntoElement};

pub(super) struct Label {
    input: Entity<InputState>,
    focus: FocusHandle,
    pub(super) previous: Option<FocusHandle>,
}

fn valid(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty() && !trimmed.contains(['\n', '\r']) && trimmed.encode_utf16().count() <= 10
}

impl ControlsEditor {
    pub(super) fn open_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(widget) = self.model.selected_widget() else {
            return;
        };
        self.cancel_touch();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(widget.label));
        let focus = cx.focus_handle().tab_stop(false);
        let previous = window.focused(cx);
        cx.subscribe_in(&input, window, |view, source, event, window, cx| {
            if !view
                .inspector
                .label
                .as_ref()
                .is_some_and(|l| &l.input == source)
            {
                return;
            }
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } => {
                    view.apply_label(window, cx);
                }
                _ => {}
            }
        })
        .detach();
        focus_text_or_container(&input, &focus, window, cx);
        if !window.last_input_was_touch() {
            input.update(cx, |input, cx| input.select_all(window, cx));
        }
        self.inspector.label = Some(Label {
            input,
            focus,
            previous,
        });
        cx.notify();
    }

    fn apply_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(label) = self.inspector.label.as_ref() else {
            return;
        };
        let value = label.input.read(cx).value();
        if !self.accepts(self.inspector.generation) || !valid(&value) {
            return;
        }
        self.model.edit(|w| w.label = value.trim().to_owned());
        self.inspector.back(window, cx);
        cx.notify();
    }

    pub(in crate::controls_editor) fn inspector_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let label = self.inspector.label.as_ref()?;
        let input = &label.input;
        let invalid = !valid(&input.read(cx).value());
        let field = text_field(
            "control-label-input",
            tr!("按钮文字"),
            input,
            invalid.then(|| tr!("请输入 1 至 10 个字符。")),
            cx,
        );
        let owner = cx.weak_entity();
        let buttons = row()
            .justify_end()
            .child(
                Button::new("control-label-cancel", tr!("取消"))
                    .variant(ButtonVariant::Outline)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.inspector.back(window, cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("control-label-apply", tr!("应用"))
                    .variant(ButtonVariant::Primary)
                    .state(ButtonState::disabled_if(invalid))
                    .on_click(cx.listener(|view, _, window, cx| view.apply_label(window, cx))),
            );
        Some(
            FormDialog::new(tr!("修改按钮文字"), &label.focus)
                .footer(buttons)
                .render(
                    column().w_full().child(field),
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            if view.inspector.has_dialog() {
                                view.inspector.back(window, cx);
                                cx.notify();
                            }
                        });
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_matches_android_utf16_limit_and_non_empty_check() {
        assert!(valid("  12345678😀  "));
        assert!(!valid("123456789😀"));
        assert!(!valid(" \t "));
        assert!(!valid("A\nB"));
    }
}
