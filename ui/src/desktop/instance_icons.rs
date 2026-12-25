use std::{fs::File, io::Read, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, Context, FocusHandle, Image, IntoElement, ParentElement as _, PathPromptOptions,
    Pixels, Styled as _, Window, div,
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

fn preset_columns(width: Pixels, rem: Pixels) -> usize {
    // Leave room on either side of the centered artwork for a selection mark.
    let tile = BUTTON_SMALL + (ICON_SMALL + SPACE_S1 + SPACE_S3) * 2.;
    let fits = |count: f32| {
        let needed = tile * count + SPACE_S3 * (count - 1.);
        ui_length(needed).to_pixels(rem) <= width
    };

    if fits(3.) {
        3
    } else if fits(2.) {
        2
    } else {
        1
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
        let dialog = FormDialog::new(tr!("选择实例图标"), &picker.focus);
        let columns = preset_columns(dialog.content_width(window), window.rem_size());
        let side = ui_length(BUTTON_SMALL).to_pixels(window.rem_size());
        let body = column()
            .child(muted(tr!("自动图标跟随实例配置。"), cx))
            .children(PRESETS.chunks(columns).enumerate().map(|(group, presets)| {
                row()
                    .gap(ui_length(SPACE_S3))
                    .children(presets.iter().enumerate().map(|(index, preset)| {
                        let id = ("icon-preset", group * columns + index);
                        let label = preset.label();
                        let selected = draft.selected == *preset;
                        let content = column()
                            .relative()
                            .w_full()
                            .items_center()
                            .py(ui_length(SPACE_S1))
                            .gap(ui_length(SPACE_S2))
                            .child(instance_icon_mark(instance, preset, side, cx))
                            .child(TEXT_LABEL.apply(div().text_center().child(label)))
                            .children(selected.then(|| {
                                div()
                                    .absolute()
                                    .top(ui_length(SPACE_S1))
                                    .right_0()
                                    .child(choice_mark(true, cx))
                            }));
                        let preset = preset.clone();
                        let button = Button::with_content(id, label, content)
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .selected(selected)
                            .focus_inside(Curve::Control)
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
                    .flex_wrap()
                    .pt(SPACE_S3)
                    .border_t(STROKE_DIVIDER)
                    .border_color(colors.divider())
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .children(draft.custom_image.as_ref().map(|image| {
                                instance_icon_mark(
                                    instance,
                                    &InstanceIcon::Custom(image.clone()),
                                    side,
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
                            .min_w_0()
                            .flex_wrap()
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

        dialog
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
    use super::{PRESETS, icon_png, icon_source, preset_columns};
    use bamboo_core::images;
    use gpui_kit::px;
    use image::{DynamicImage, Rgba, RgbaImage};

    #[test]
    fn icon_grid_reflows_inside_the_dialog_and_keeps_complete_rows() {
        for (width, scale, expected) in [(472., 1., 3), (290., 1., 2), (290., 1.5, 1)] {
            let columns = preset_columns(px(width), px(16. * scale));
            assert_eq!(columns, expected);
            assert_eq!(PRESETS.len() % columns, 0);
        }
    }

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
