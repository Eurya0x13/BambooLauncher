use std::{fs::File, io::Read, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, Context, FocusHandle, Image, IntoElement, ParentElement as _, PathPromptOptions,
    Styled as _, Window, div,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, FormDialog, IconName, StatusTone, inline_icon, palette,
    status, tokens::*,
};
use crate::desktop::{
    app_shell::{AppShell, Route},
    assets::decode_thumbnail,
    catalog::VersionKind,
    model::{Instance, InstanceIcon, ItemId},
    widgets::{column, instance_icon_mark, muted, row},
};

const IMAGE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IconTarget {
    Wizard,
    Instance(ItemId),
}

pub(super) struct IconDraft {
    pub selected: InstanceIcon,
    custom_image: Option<Arc<Image>>,
    trigger: FocusHandle,
}

impl IconDraft {
    pub(super) fn new(selected: InstanceIcon, trigger: FocusHandle) -> Self {
        let custom_image = match &selected {
            InstanceIcon::Custom(image) => Some(image.clone()),
            _ => None,
        };

        Self {
            selected,
            custom_image,
            trigger,
        }
    }

    fn select(&mut self, icon: InstanceIcon) {
        if let InstanceIcon::Custom(image) = &icon {
            self.custom_image = Some(image.clone());
        }

        self.selected = icon;
    }
}

pub(super) struct IconPicker {
    target: IconTarget,
    trigger: FocusHandle,
    focus: FocusHandle,
    preset_focus: FocusHandle,
    browse_focus: FocusHandle,
    loading: bool,
    error: Option<&'static str>,
}

const PRESETS: [InstanceIcon; 6] = [
    InstanceIcon::Auto,
    InstanceIcon::Bamboo,
    InstanceIcon::Block(VersionKind::Release),
    InstanceIcon::Block(VersionKind::Legacy),
    InstanceIcon::Block(VersionKind::Snapshot),
    InstanceIcon::Block(VersionKind::April),
];

impl InstanceIcon {
    fn label(&self) -> &'static str {
        match self {
            Self::Auto => tr!("自动选择"),
            Self::Bamboo => tr!("方块竹林"),
            Self::Block(VersionKind::Release) => tr!("草方块"),
            Self::Block(VersionKind::Legacy) => tr!("基岩"),
            Self::Block(VersionKind::Snapshot) => tr!("命令方块"),
            Self::Block(VersionKind::April) => tr!("毒马铃薯块"),
            Self::Custom(_) => tr!("自定义图标"),
        }
    }
}

impl AppShell {
    fn icon_draft(&self, target: IconTarget) -> Option<&IconDraft> {
        match (self.route, target) {
            (Route::Create, IconTarget::Wizard) => {
                let wizard = self
                    .wizard
                    .as_ref()
                    .filter(|wizard| wizard.reviewing_settings())?;
                Some(&wizard.form.as_ref()?.icon)
            }
            (Route::Detail(active), IconTarget::Instance(id))
                if active == id && self.detail.is_editing(id) =>
            {
                Some(&self.detail.settings.get(&id)?.icon)
            }
            _ => None,
        }
    }

    fn icon_draft_mut(&mut self, target: IconTarget) -> Option<&mut IconDraft> {
        match (self.route, target) {
            (Route::Create, IconTarget::Wizard) => {
                let wizard = self
                    .wizard
                    .as_mut()
                    .filter(|wizard| wizard.reviewing_settings())?;
                Some(&mut wizard.form.as_mut()?.icon)
            }
            (Route::Detail(active), IconTarget::Instance(id))
                if active == id && self.detail.is_editing(id) =>
            {
                Some(&mut self.detail.settings.get_mut(&id)?.icon)
            }
            _ => None,
        }
    }

    pub(super) fn instance_icon_entry(
        &self,
        instance: &Instance,
        draft: &IconDraft,
        target: IconTarget,
        cx: &Context<Self>,
    ) -> Button {
        let label = draft.selected.label();
        let description =
            if matches!(target, IconTarget::Instance(_)) && draft.selected != instance.icon {
                tr_format!("{label} - 待保存", label = label)
            } else {
                label.to_owned()
            };

        let content = row()
            .w_full()
            .py(SPACE_S1)
            .child(instance_icon_mark(
                instance,
                &draft.selected,
                false,
                BUTTON_LARGE,
                cx,
            ))
            .child(
                column()
                    .flex_1()
                    .gap(SPACE_S1)
                    .child(TEXT_H3.apply(div().child(tr!("实例图标"))))
                    .child(TEXT_CAPTION.apply(muted(description, cx))),
            )
            .child(TEXT_LABEL.centered_label(div(), tr!("更换"), 1.0))
            .child(inline_icon(IconName::ChevronRight));

        Button::with_content("change-instance-icon", tr!("更换实例图标"), content)
            .tile()
            .full_width()
            .variant(ButtonVariant::Secondary)
            .surface_opacity(self.appearance.workspace_surface_opacity())
            .track_focus(&draft.trigger)
            .on_click(
                cx.listener(move |view, _, window, cx| view.open_instance_icon(target, window, cx)),
            )
    }

    fn open_instance_icon(
        &mut self,
        target: IconTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.icon_draft(target) else {
            return;
        };

        let custom_selected = matches!(draft.selected, InstanceIcon::Custom(_));
        let picker = IconPicker {
            target,
            trigger: draft.trigger.clone(),
            focus: cx.focus_handle().tab_stop(false),
            preset_focus: cx.focus_handle(),
            browse_focus: cx.focus_handle(),
            loading: false,
            error: None,
        };

        if custom_selected {
            picker.browse_focus.focus(window, cx);
        } else {
            picker.preset_focus.focus(window, cx);
        }

        self.icon_picker = Some(picker);
        cx.notify();
    }

    pub(super) fn dismiss_instance_icon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.icon_picker.is_none() {
            return false;
        }

        self.close_instance_icon(None, window, cx);
        true
    }

    fn close_instance_icon(
        &mut self,
        selected: Option<InstanceIcon>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.icon_picker.take() else {
            return;
        };

        if let Some(draft) = self
            .icon_draft_mut(picker.target)
            .filter(|draft| draft.trigger == picker.trigger)
        {
            if let Some(icon) = selected {
                draft.select(icon);
            }

            picker.trigger.focus(window, cx);
        }

        cx.notify();
    }

    fn choose_icon_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.icon_picker else {
            return;
        };

        if picker.loading {
            return;
        }

        picker.loading = true;
        picker.error = None;
        let identity = picker.focus.clone();
        let target = picker.target;
        let trigger = picker.trigger.clone();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择实例图标").into()),
        });

        cx.spawn_in(window, async move |view, cx| {
            let result = match selection.await {
                Ok(Ok(Some(mut paths))) => {
                    if let Some(path) = paths.pop() {
                        cx.background_executor()
                            .spawn(async move { load_icon(path).map(Some) })
                            .await
                    } else {
                        Ok(None)
                    }
                }
                Ok(Ok(None)) => Ok(None),
                _ => Err(tr!("未能打开文件选择器。")),
            };

            let _ = view.update_in(cx, |view, window, cx| {
                if !view
                    .icon_draft(target)
                    .is_some_and(|draft| draft.trigger == trigger)
                {
                    return;
                }

                let Some(picker) = view
                    .icon_picker
                    .as_mut()
                    .filter(|picker| picker.target == target && picker.focus == identity)
                else {
                    return;
                };

                picker.loading = false;

                if let Ok(Some(image)) = result {
                    view.close_instance_icon(Some(InstanceIcon::Custom(image)), window, cx);
                } else {
                    picker.error = result.err();
                    picker.browse_focus.focus(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn instance_icon_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.icon_picker.as_ref()?;
        let draft = self.icon_draft(picker.target)?;

        match picker.target {
            IconTarget::Wizard => {
                let instance = self.wizard.as_ref()?.settings_model(cx)?;
                Some(self.render_icon_picker(&instance, draft, picker, window, cx))
            }
            IconTarget::Instance(id) => {
                let instance = self.library.instance(id)?;
                Some(self.render_icon_picker(instance, draft, picker, window, cx))
            }
        }
    }

    fn render_icon_picker(
        &self,
        instance: &Instance,
        draft: &IconDraft,
        picker: &IconPicker,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let using_local = matches!(draft.selected, InstanceIcon::Custom(_));
        let body = column()
            .child(muted(tr!("自动图标跟随实例配置。"), cx))
            .children(PRESETS.chunks(3).enumerate().map(|(group, presets)| {
                row().children(presets.iter().enumerate().map(|(index, preset)| {
                    let content = column()
                        .w_full()
                        .items_center()
                        .py(SPACE_S1)
                        .child(instance_icon_mark(
                            instance,
                            preset,
                            false,
                            BUTTON_SMALL,
                            cx,
                        ))
                        .child(preset.label());
                    let selected = draft.selected == *preset;
                    let preset = preset.clone();
                    let button = Button::with_content(
                        ("icon-preset", group * 3 + index),
                        preset.label(),
                        content,
                    )
                    .tile()
                    .full_width()
                    .variant(ButtonVariant::Outline)
                    .selected(selected)
                    .state(ButtonState::disabled_if(picker.loading))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.close_instance_icon(Some(preset.clone()), window, cx);
                    }));

                    let button = if selected {
                        button.track_focus(&picker.preset_focus)
                    } else {
                        button
                    };

                    div().flex_1().child(button)
                }))
            }))
            .child(
                row()
                    .justify_between()
                    .pt(SPACE_S3)
                    .border_t(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .children(draft.custom_image.as_ref().map(|image| {
                                instance_icon_mark(
                                    instance,
                                    &InstanceIcon::Custom(image.clone()),
                                    false,
                                    BUTTON_SMALL,
                                    cx,
                                )
                            }))
                            .child(
                                column()
                                    .gap(SPACE_S1)
                                    .child(TEXT_H3.apply(div().child(tr!("自定义图标"))))
                                    .child(TEXT_CAPTION.apply(muted(
                                        if using_local {
                                            tr!("当前使用本地图片")
                                        } else {
                                            tr!("PNG、JPEG、WebP、GIF")
                                        },
                                        cx,
                                    ))),
                            ),
                    )
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .children(draft.custom_image.as_ref().filter(|_| !using_local).map(
                                |image| {
                                    let image = image.clone();

                                    Button::new("reuse-local-icon", tr!("使用已选图片"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .state(ButtonState::disabled_if(picker.loading))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.close_instance_icon(
                                                Some(InstanceIcon::Custom(image.clone())),
                                                window,
                                                cx,
                                            );
                                        }))
                                },
                            ))
                            .child(
                                Button::new(
                                    "browse-icon-file",
                                    if draft.custom_image.is_some() {
                                        tr!("更换本地图片")
                                    } else {
                                        tr!("选择本地图片")
                                    },
                                )
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .track_focus(&picker.browse_focus)
                                .state(if picker.loading {
                                    ButtonState::Loading
                                } else {
                                    ButtonState::Ready
                                })
                                .on_click(cx.listener(
                                    |view, _, window, cx| view.choose_icon_file(window, cx),
                                )),
                            ),
                    ),
            )
            .children(
                picker
                    .error
                    .map(|issue| status(issue, StatusTone::Danger, cx)),
            );
        let close = Button::icon_only("close-icon-dialog", tr!("关闭图标选择"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(
                cx.listener(|view, _, window, cx| view.close_instance_icon(None, window, cx)),
            );
        let owner = cx.weak_entity();

        FormDialog::new(tr!("选择实例图标"), &picker.focus)
            .trailing(close)
            .render(
                body,
                move |window, cx| {
                    let _ = owner.update(cx, |view, cx| view.close_instance_icon(None, window, cx));
                },
                window,
                cx,
            )
            .into_any_element()
    }
}

fn load_icon(path: PathBuf) -> Result<Arc<Image>, &'static str> {
    let file = File::open(path).map_err(|_| tr!("无法读取图片。"))?;
    let metadata = file.metadata().map_err(|_| tr!("无法读取图片。"))?;

    if !metadata.is_file() {
        return Err(tr!("请选择本地图片文件。"));
    }

    if metadata.len() > IMAGE_LIMIT as u64 {
        return Err(tr!("请选择不超过 8 MB 的图片。"));
    }

    let mut bytes = Vec::new();
    file.take(IMAGE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| tr!("无法读取图片。"))?;

    if bytes.len() > IMAGE_LIMIT {
        return Err(tr!("请选择不超过 8 MB 的图片。"));
    }

    decode_thumbnail(&bytes, 192, 192)
        .ok_or(tr!("无法打开图片。请选择有效的 PNG、JPEG、WebP 或 GIF。"))
}
