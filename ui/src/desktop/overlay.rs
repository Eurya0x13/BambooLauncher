use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _,
    ScrollHandle, Styled as _, Window, div,
};
use std::time::Instant;

use crate::design_system::{
    Button, ButtonVariant, FormDialog, HoldButton, InputEvent, InputState, motion_progress,
    palette, scrollable, text_field, tokens::*,
};

use super::{
    app_shell::AppShell,
    widgets::{column, focus_text_or_container, muted, row},
};

type ConfirmAction = Box<dyn FnOnce(&mut AppShell, &mut Window, &mut Context<AppShell>)>;
type PromptAction = Box<dyn FnOnce(&mut AppShell, String, &mut Window, &mut Context<AppShell>)>;
type ValidateName = Box<dyn Fn(&AppShell, &str) -> Option<&'static str>>;
type PromptFields = Box<dyn Fn(&Context<AppShell>) -> AnyElement>;

enum DialogBody {
    Confirm {
        description: String,
        lines: Vec<String>,
        scroll: ScrollHandle,
        fields: Option<PromptFields>,
        action: ConfirmAction,
    },
    Prompt {
        label: &'static str,
        input: Entity<InputState>,
        validate: ValidateName,
        fields: Option<PromptFields>,
        action: PromptAction,
        error: Option<&'static str>,
    },
}

pub(super) struct Overlay {
    title: &'static str,
    button: &'static str,
    variant: ButtonVariant,
    hold: bool,
    focus: FocusHandle,
    cancel_focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    closing: Option<Instant>,
    body: DialogBody,
}

impl AppShell {
    pub(super) fn confirm(
        &mut self,
        title: &'static str,
        description: String,
        lines: Vec<String>,
        button: &'static str,
        variant: ButtonVariant,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.confirm_with_fields(
            title,
            description,
            lines,
            button,
            variant,
            window,
            cx,
            None,
            action,
        );
    }

    pub(super) fn confirm_hold(
        &mut self,
        title: &'static str,
        description: String,
        button: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.confirm(
            title,
            description,
            Vec::new(),
            button,
            ButtonVariant::Danger,
            window,
            cx,
            action,
        );
        if let Some(dialog) = self.overlay.as_mut() {
            dialog.hold = true;
        }
    }

    pub(super) fn confirm_with_fields(
        &mut self,
        title: &'static str,
        description: String,
        lines: Vec<String>,
        button: &'static str,
        variant: ButtonVariant,
        window: &mut Window,
        cx: &mut Context<Self>,
        fields: Option<PromptFields>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let return_focus = window.focused(cx);
        let cancel_focus = cx.focus_handle();
        cancel_focus.focus(window, cx);
        self.overlay = Some(Overlay {
            closing: None,
            hold: false,
            title,
            button,
            variant,
            return_focus,
            cancel_focus,
            focus: cx.focus_handle().tab_stop(false),
            body: DialogBody::Confirm {
                description,
                lines,
                scroll: ScrollHandle::new(),
                fields,
                action: Box::new(action),
            },
        });
        cx.notify();
    }

    pub(super) fn prompt(
        &mut self,
        title: &'static str,
        label: &'static str,
        value: String,
        button: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        validate: impl Fn(&Self, &str) -> Option<&'static str> + 'static,
        action: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.prompt_with_fields(
            title, label, value, button, window, cx, validate, None, action,
        );
    }

    pub(super) fn prompt_with_fields(
        &mut self,
        title: &'static str,
        label: &'static str,
        value: String,
        button: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        validate: impl Fn(&Self, &str) -> Option<&'static str> + 'static,
        fields: Option<PromptFields>,
        action: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(label)
        });
        let return_focus = window.focused(cx);
        let focus = cx.focus_handle().tab_stop(false);

        focus_text_or_container(&input, &focus, window, cx);

        if fields.is_none() && !window.last_input_was_touch() {
            input.update(cx, |input, cx| input.select_all(window, cx));
        }

        let identity = focus.clone();
        cx.subscribe_in(&input, window, move |view, source, event, window, cx| {
            // An input can emit a final event after its dialog has been replaced.
            let Some(DialogBody::Prompt {
                input,
                error,
                fields,
                ..
            }) = view.overlay.as_mut().map(|dialog| &mut dialog.body)
            else {
                return;
            };

            if input.entity_id() != source.entity_id() {
                return;
            }

            match event {
                InputEvent::Change => {
                    if error.take().is_some() {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                } if fields.is_none() => {
                    view.submit_overlay(&identity, false, window, cx);
                }
                _ => {}
            }
        })
        .detach();
        self.overlay = Some(Overlay {
            closing: None,
            hold: false,
            title,
            button,
            variant: ButtonVariant::Primary,
            focus,
            cancel_focus: cx.focus_handle(),
            return_focus,
            body: DialogBody::Prompt {
                label,
                input,
                error: None,
                fields,
                validate: Box::new(validate),
                action: Box::new(action),
            },
        });
        cx.notify();
    }

    pub(super) fn dismiss_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.overlay.is_none() {
            return false;
        }

        self.close_overlay(window, cx);
        true
    }

    fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.overlay.as_mut() else {
            return;
        };

        if dialog.closing.is_some() {
            return;
        }

        if cx.reduce_motion() {
            return self.finish_close_overlay(window, cx);
        }

        let started = Instant::now();
        dialog.closing = Some(started);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(MOTION_FAST).await;
            let _ = view.update_in(cx, |view, window, cx| {
                // An action elsewhere may already have opened another dialog.
                if view.overlay.as_ref().and_then(|d| d.closing) == Some(started) {
                    view.finish_close_overlay(window, cx);
                }
            });
        })
        .detach();
    }

    fn finish_close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.overlay.take() {
            if let Some(focus) = dialog.return_focus {
                focus.focus(window, cx);
            }

            cx.notify();
        }
    }

    fn cancel_overlay(
        &mut self,
        identity: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.as_ref().is_some_and(|d| &d.focus == identity) {
            self.close_overlay(window, cx);
        }
    }

    fn submit_overlay(
        &mut self,
        identity: &FocusHandle,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Ignore ordinary submits and callbacks from a replaced or closing confirmation.
        if self
            .overlay
            .as_ref()
            .is_none_or(|d| d.closing.is_some() || &d.focus != identity || d.hold != held)
        {
            return;
        }

        let Some(mut dialog) = self.overlay.take() else {
            return;
        };

        let value = match &mut dialog.body {
            DialogBody::Prompt {
                input,
                validate,
                error,
                ..
            } => {
                let value = input.read(cx).value().trim().to_owned();
                *error = if value.is_empty() {
                    Some(tr!("请输入名称。"))
                } else {
                    validate(self, &value)
                };

                if error.is_some() {
                    focus_text_or_container(input, &dialog.focus, window, cx);
                    self.overlay = Some(dialog);
                    cx.notify();
                    return;
                }

                value
            }
            DialogBody::Confirm { .. } => String::new(),
        };

        if let Some(focus) = dialog.return_focus {
            focus.focus(window, cx);
        }

        match dialog.body {
            DialogBody::Confirm { action, .. } => action(self, window, cx),
            DialogBody::Prompt { action, .. } => action(self, value, window, cx),
        }

        cx.notify();
    }

    pub(super) fn overlay_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.overlay.as_ref()?;
        let colors = palette(cx);
        let content =
            match &dialog.body {
                DialogBody::Confirm {
                    description,
                    lines,
                    scroll,
                    fields,
                    ..
                } => column()
                    .min_h_0()
                    .child(muted(description.clone(), cx).flex_shrink_0())
                    .children(fields.as_ref().map(|fields| fields(cx)))
                    .children((!lines.is_empty()).then(|| {
                        scrollable(
                            "confirm-lines",
                            scroll,
                            column()
                                .pr(SPACE_S3)
                                .gap(SPACE_S1)
                                .children(lines.iter().map(|line| {
                                    let (name, detail) = line
                                        .split_once('\n')
                                        .map_or((line.as_str(), None), |(a, b)| (a, Some(b)));
                                    column()
                                        .flex_shrink_0()
                                        .py(SPACE_S2)
                                        .gap(SPACE_S1)
                                        .border_b(STROKE_DIVIDER)
                                        .border_color(colors.border)
                                        .child(TEXT_LABEL.apply(div().child(name.to_owned())))
                                        .children(detail.map(|text| {
                                            TEXT_CAPTION.apply(muted(text.to_owned(), cx))
                                        }))
                                })),
                        )
                    }))
                    .into_any_element(),
                DialogBody::Prompt {
                    label,
                    input,
                    error,
                    fields,
                    ..
                } => column()
                    .gap(SPACE_S3)
                    .child(text_field("prompt-input", label, input, *error, cx))
                    .children(fields.as_ref().map(|fields| fields(cx)))
                    .into_any_element(),
            };
        let identity = dialog.focus.clone();
        let submit = if dialog.hold {
            let owner = cx.weak_entity();
            HoldButton::new(&dialog.focus, dialog.button)
                .disabled(dialog.closing.is_some())
                .on_confirm(move |window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        view.submit_overlay(&identity, true, window, cx);
                    });
                })
                .into_any_element()
        } else {
            Button::new("submit-dialog", dialog.button)
                .tile()
                .variant(dialog.variant)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.submit_overlay(&identity, false, window, cx);
                }))
                .into_any_element()
        };
        let cancel = dialog.focus.clone();
        let body = column().min_h_0().gap(SPACE_S6).child(content).child(
            row()
                .flex_shrink_0()
                .justify_end()
                .child(
                    Button::new("cancel-dialog", tr!("取消"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .track_focus(&dialog.cancel_focus)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.cancel_overlay(&cancel, window, cx)
                        })),
                )
                .child(submit),
        );
        let owner = cx.weak_entity();
        let identity = dialog.focus.clone();
        let exit = dialog.closing.map_or(0., |started| {
            let progress = motion_progress(started, Instant::now(), MOTION_FAST);
            if progress < 1. {
                window.request_animation_frame();
            }

            progress
        });

        // Lists and extra options need the regular width.
        let alert = match &dialog.body {
            DialogBody::Confirm { lines, fields, .. } => lines.is_empty() && fields.is_none(),
            DialogBody::Prompt { fields, .. } => fields.is_none(),
        };

        Some(
            FormDialog::new(dialog.title, &dialog.focus)
                .alert(alert)
                .exit_progress(exit)
                .render(
                    body,
                    move |window, cx| {
                        let _ =
                            owner.update(cx, |view, cx| view.cancel_overlay(&identity, window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }
}
