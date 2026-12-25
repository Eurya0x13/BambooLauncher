use std::{fs::File, io::Read, path::PathBuf, sync::Arc};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FocusHandle, Image, IntoElement, ParentElement as _, PathPromptOptions,
    Styled as _, Window, div,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Continuous as _, Curve, FormDialog, IconName, StatusTone,
    choice_mark, palette, status, tokens::*,
};
use crate::desktop::{
    app_shell::{AppShell, Route},
    catalog::VersionKind,
    model::{Instance, InstanceIcon, ItemId},
    widgets::{column, instance_icon_mark, muted, row},
};

const IMAGE_LIMIT: usize = 8 * 1024 * 1024;

/// Keep the island visible when a player chooses a specific instance icon.
pub(super) fn landscape_badge(
    instance: &Instance,
    side: gpui_kit::Pixels,
    cx: &gpui_kit::App,
) -> Option<gpui_kit::Div> {
    if cfg!(target_os = "android") || matches!(instance.icon, InstanceIcon::Auto) {
        return None;
    }

    let colors = palette(cx);
    Some(
        div()
            .absolute()
            .size(side)
            .bottom_0()
            .right_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.floating_surface())
            .rounded(side * 0.3)
            .g2(Curve::Uniform(side * 0.3))
            .child(instance_icon_mark(
                instance,
                &instance.icon,
                false,
                side * 0.76,
                cx,
            )),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IconTarget {
    Wizard,
    Instance(ItemId),
}

use bamboo_ui_create::IconDraft;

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

    #[cfg(not(target_os = "android"))]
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
            .child(crate::design_system::inline_icon(IconName::ChevronRight));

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

    pub(super) fn open_instance_icon(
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
        let desktop = !cfg!(target_os = "android");
        let columns = if desktop && window.viewport_size().width < window.rem_size() * 25. {
            2
        } else {
            3
        };
        let body = column()
            .child(muted(tr!("自动图标跟随实例配置。"), cx))
            .children(PRESETS.chunks(columns).enumerate().map(|(group, presets)| {
                row().children(presets.iter().enumerate().map(|(index, preset)| {
                    let id = ("icon-preset", group * columns + index);
                    let label = preset.label();
                    let side = if desktop { BUTTON_MEDIUM } else { BUTTON_SMALL };
                    let art = instance_icon_mark(instance, preset, false, side, cx);
                    let selected = draft.selected == *preset;
                    let preset = preset.clone();
                    let slot = column().w_full().items_center();
                    let button = if desktop {
                        let check = selected.then(|| {
                            div()
                                .absolute()
                                .top(SPACE_S2)
                                .right(SPACE_S2)
                                .child(choice_mark(true, cx))
                        });
                        Button::animated(id, label, 165, move |f| {
                            let surface = if selected {
                                colors.accent_layer(colors.surface_selected, f.hover, f.depth)
                            } else {
                                colors.state_layer(colors.canvas, f.hover, f.depth)
                            };
                            slot.relative()
                                .py(ui_length(SPACE_S3))
                                .gap(ui_length(SPACE_S2))
                                .bg(surface)
                                .g2(Curve::Panel)
                                .text_color(if selected {
                                    colors.on_selected
                                } else {
                                    colors.text
                                })
                                .child(
                                    div()
                                        .relative()
                                        .top(gpui_kit::px(2. * (f.icon_depth - f.icon_hover)))
                                        .child(art),
                                )
                                .child(TEXT_LABEL.apply(div().text_center().child(label)))
                                .children(check)
                        })
                        .focus_inside(Curve::Panel)
                        .selected_in_content(selected)
                    } else {
                        let content = slot.py(SPACE_S1).child(art).child(label);
                        Button::with_content(id, label, content)
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .selected(selected)
                    }
                    .full_width()
                    .state(ButtonState::disabled_if(picker.loading))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.close_instance_icon(Some(preset.clone()), window, cx);
                    }));

                    let button = if selected {
                        button.track_focus(&picker.preset_focus)
                    } else {
                        button
                    };

                    div().flex_1().min_w_0().child(button)
                }))
            }))
            .child(
                row()
                    .justify_between()
                    .pt(SPACE_S3)
                    .when_else(
                        desktop,
                        |el| el.flex_wrap().pt(SPACE_S1),
                        |el| el.border_t(STROKE_DIVIDER).border_color(colors.border),
                    )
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
                            .when(desktop, |el| el.flex_wrap())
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

    #[cfg(target_os = "android")]
    let icon = super::assets::decode_thumbnail(&bytes, 192, 192);

    #[cfg(not(target_os = "android"))]
    let icon =
        icon_png(&bytes).map(|png| Arc::new(Image::from_bytes(gpui_kit::ImageFormat::Png, png)));

    icon.ok_or(tr!("无法打开图片。请选择有效的 PNG、JPEG、WebP 或 GIF。"))
}

#[cfg(not(target_os = "android"))]
fn icon_png(bytes: &[u8]) -> Option<Vec<u8>> {
    use bamboo_core::images;

    let source = icon_source(images::decode(bytes)?);
    images::png(source.resize_to_fill(192, 192, image::imageops::FilterType::Lanczos3))
}

// resize_to_fill scales the entire long edge before cropping. Trim equal margins
// first, retaining the original center and enough pixels for the Lanczos kernel.
#[cfg(not(target_os = "android"))]
fn icon_source(image: image::DynamicImage) -> image::DynamicImage {
    let (w, h) = (image.width(), image.height());
    let short = w.min(h);
    if w.max(h) <= (short * 4).max(9) {
        return image;
    }

    let keep = short + short.max(6);
    let x = w.saturating_sub(keep) / 2;
    let y = h.saturating_sub(keep) / 2;
    image.crop_imm(x, y, w - x * 2, h - y * 2)
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::{icon_png, icon_source};
    use bamboo_core::images;
    use image::{DynamicImage, Rgba, RgbaImage};

    #[test]
    fn extreme_icon_sources_keep_the_center_before_resampling() {
        for (w, h) in [(8192, 1), (1, 8192), (8191, 3), (3, 8191)] {
            let pixels = RgbaImage::from_fn(w, h, |x, y| {
                if x.abs_diff(w / 2) <= 3 && y.abs_diff(h / 2) <= 3 {
                    Rgba([72, 96, 144, 128])
                } else {
                    Rgba([0, 0, 0, 0])
                }
            });
            let source = DynamicImage::ImageRgba8(pixels);
            let bounded = icon_source(source.clone());
            assert!(bounded.width().max(bounded.height()) <= 9);
            let bytes = images::png(source).unwrap();
            let icon = images::decode(&icon_png(&bytes).unwrap())
                .unwrap()
                .into_rgba8();
            assert_eq!(icon.dimensions(), (192, 192));
            assert_eq!(icon.get_pixel(96, 96).0, [72, 96, 144, 128]);
        }
    }

    #[test]
    fn ordinary_instance_icons_match_the_previous_thumbnail() {
        let source = RgbaImage::from_fn(81, 48, |x, y| Rgba([x as u8, y as u8, 90, 120]));
        let bytes = images::png(DynamicImage::ImageRgba8(source)).unwrap();
        assert_eq!(
            icon_png(&bytes).unwrap(),
            images::thumbnail_png(&bytes, 192, 192).unwrap()
        );
    }
}
