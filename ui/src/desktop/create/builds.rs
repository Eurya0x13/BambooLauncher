//! Search and commit one loader build without leaving the current step.
use super::*;
use crate::design_system::{FormDialog, InputEvent, PickerBar, inline_icon, motion_progress};
use crate::desktop::{catalog::loader_icon, widgets::picture};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::{Div, Focusable as _, KeyDownEvent, Pixels, SharedString, WeakEntity, px};
use std::time::Instant;

impl AppShell {
    pub(super) fn open_loader_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wizard) = &mut self.wizard else {
            return;
        };
        let Some(LoaderVersionState::Ready(builds)) = wizard.loader_versions.get(&wizard.loader)
        else {
            return;
        };
        let options = LoaderOptions::new(builds.clone(), wizard.build.as_deref());
        let query = input("搜索版本号", window, cx, |view, cx| {
            view.filter_loader_rows(None, cx);
        });
        cx.subscribe_in(&query, window, |view, source, event, window, cx| {
            if !matches!(
                event,
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false
                }
            ) {
                return;
            }
            if let Some(picker) = view.wizard.as_ref().and_then(|w| w.picker.as_ref())
                && picker.query.entity_id() == source.entity_id()
                && let Some(build) = picker.options.get(picker.options.cursor())
            {
                view.pick_loader_build(build.version.clone(), window, cx);
            }
        })
        .detach();

        let picker = LoaderPicker {
            query,
            focus: cx.focus_handle().tab_stop(false),
            scroll: UniformListScrollHandle::new(),
            options,
            closing: None,
        };
        picker
            .scroll
            .scroll_to_item(picker.options.cursor(), ScrollStrategy::Center);
        update_placeholder(&picker, window, cx);
        picker.focus.focus(window, cx);
        wizard.picker = Some(picker);
        cx.notify();
    }

    fn filter_loader_rows(&mut self, stable: Option<bool>, cx: &mut Context<Self>) {
        let Some(wizard) = &mut self.wizard else {
            return;
        };
        let Some(picker) = &mut wizard.picker else {
            return;
        };
        let query = picker.query.read(cx).value();
        let stable = stable.unwrap_or_else(|| picker.options.stable_only());
        picker
            .options
            .filter(&query, stable, wizard.build.as_deref());
        if picker.options.count() > 0 {
            picker
                .scroll
                .scroll_to_item(picker.options.cursor(), ScrollStrategy::Center);
        }
    }

    fn pick_loader_build(&mut self, version: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(wizard) = &mut self.wizard
            && wizard.picker.as_ref().is_some_and(|p| p.closing.is_none())
            && wizard
                .builds(wizard.loader)
                .iter()
                .any(|b| b.version == version)
        {
            wizard.build = Some(version);
            self.close_loader_picker(window, cx);
        }
    }

    fn loader_picker_keys(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers != Default::default() {
            return;
        }
        let Some(picker) = self.wizard.as_mut().and_then(|w| w.picker.as_mut()) else {
            return;
        };
        if picker.closing.is_some() {
            cx.stop_propagation();
            return;
        }

        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.close_loader_picker(window, cx),
            "/" if !picker.query.focus_handle(cx).is_focused(window) => {
                picker.query.focus_handle(cx).focus(window, cx);
            }
            "enter" if picker.focus.is_focused(window) => {
                if let Some(build) = picker.options.get(picker.options.cursor()) {
                    let version = build.version.clone();
                    self.pick_loader_build(version, window, cx);
                }
            }
            "up" | "down" if picker.options.count() > 0 => {
                picker.options.step(if key == "up" { -1 } else { 1 });
                picker
                    .scroll
                    .scroll_to_item(picker.options.cursor(), ScrollStrategy::Nearest);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(in crate::desktop) fn loader_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.route != Route::Create {
            return None;
        }
        let wizard = self.wizard.as_ref()?;
        let picker = wizard.picker.as_ref()?;
        let (game, _) = wizard.loader_game()?;
        let close = Button::icon_only("cancel-loader-picker", tr!("关闭版本选择"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| view.close_loader_picker(window, cx)));
        let title = tr_format!("{} 版本", wizard.loader.label());
        let tools = row()
            .child(TEXT_LABEL.apply(muted(format!("Minecraft {game}"), cx)))
            .child(close);
        let search = div().flex_1().min_w_0().child(PickerBar::search(
            "loader-version-query",
            tr!("搜索加载器版本"),
            &picker.query,
            cx,
        ));
        let filters =
            row()
                .gap(SPACE_S2)
                .child(search)
                .when(picker.options.has_channels(), |bar| {
                    bar.child(PickerBar::segmented(
                        "loader-release-channel",
                        tr!("加载器版本"),
                        &[(None, tr!("全部")), (None, tr!("稳定版"))],
                        usize::from(picker.options.stable_only()),
                        cx.listener(|view, index, window, cx| {
                            view.filter_loader_rows(Some(*index == 1), cx);
                            if let Some(picker) =
                                view.wizard.as_ref().and_then(|w| w.picker.as_ref())
                            {
                                update_placeholder(picker, window, cx);
                                picker.focus.focus(window, cx);
                            }
                            cx.notify();
                        }),
                        cx,
                    ))
                });

        let header = ui_length(BUTTON_MEDIUM).to_pixels(window.rem_size());
        let height = ui_length(PickerBar::height()).to_pixels(window.rem_size());
        let available = window.viewport_size().height - px(116.) - header - height;
        let rows = (f32::from(available) / f32::from(height))
            .floor()
            .clamp(2., 7.);
        // Keep the panel still as the result count changes while typing.
        let area = height * rows.min(picker.options.catalog_count().max(1) as f32);
        let list = if picker.options.count() == 0 {
            div()
                .h(area)
                .flex()
                .items_center()
                .justify_center()
                .child(muted(tr!("没有匹配的加载器版本。"), cx))
        } else {
            build_list(picker, wizard.build.clone(), height, area, cx.weak_entity())
        };

        let owner = cx.weak_entity();
        let icon = loader_icon(wizard.loader).map(|path| picture(path, ICON_LARGE));
        let on_key = cx.listener(Self::loader_picker_keys);
        let exit = picker.closing.map_or(0., |started| {
            if cx.reduce_motion() {
                return 1.;
            }
            let progress = motion_progress(started, Instant::now(), MOTION_FAST);
            if progress < 1. {
                window.request_animation_frame();
            }
            progress
        });
        let dialog = FormDialog::new(title, &picker.focus)
            .exit_progress(exit)
            .picker()
            .leading(icon)
            .trailing(tools)
            .render(
                column().gap(SPACE_S2).child(filters).child(list),
                move |window, cx| {
                    let _ = owner.update(cx, |view, cx| view.close_loader_picker(window, cx));
                },
                window,
                cx,
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .capture_key_down(on_key)
                .child(dialog)
                .into_any_element(),
        )
    }
}

fn update_placeholder(picker: &LoaderPicker, window: &mut Window, cx: &mut Context<AppShell>) {
    let count = picker.options.channel_count();
    picker.query.update(cx, |input, cx| {
        input.set_placeholder(tr_format!("搜索 {} 个版本", count), window, cx);
    });
}

fn build_list(
    picker: &LoaderPicker,
    chosen: Option<String>,
    height: Pixels,
    area: Pixels,
    owner: WeakEntity<AppShell>,
) -> Div {
    let options = picker.options.clone();
    let track = if height * options.count() as f32 > area {
        Scrollbar::width()
    } else {
        Pixels::ZERO
    };
    let focus = picker.focus.clone();
    let viewport = picker.scroll.0.borrow().base_handle.clone();
    let rows = uniform_list(
        "loader-build-options",
        options.count(),
        move |range, _, cx| {
            let colors = palette(cx);
            range
                .filter_map(|i| {
                    let build = options.get(i)?;
                    let selected = chosen.as_deref() == Some(build.version.as_str());
                    let version = SharedString::from(build.version.clone());
                    let active = i == options.cursor();
                    let label = version.clone();
                    let tag = loader_build_tag(build, cx);
                    let owner = owner.clone();
                    let button =
                        Button::animated(version.clone(), version.clone(), 150, move |f| {
                            let bg = if active {
                                colors.surface_selected
                            } else {
                                colors.surface_hover.opacity(f.hover)
                            };
                            TEXT_ACTION
                                .apply(row())
                                .w_full()
                                .h(ui_length(BUTTON_MEDIUM))
                                .px(ui_length(SPACE_S3))
                                .bg(bg.blend(colors.surface_pressed.opacity(f.depth.max(0.))))
                                .g2(Curve::Control)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(label),
                                )
                                .child(tag)
                                .child(
                                    div()
                                        .w(ICON_INLINE)
                                        .text_color(colors.accent)
                                        .children(selected.then(|| inline_icon(IconName::Check))),
                                )
                        });
                    let button = PickerBar::item(button)
                        .selected_in_content(selected)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.pick_loader_build(version.to_string(), window, cx);
                            });
                        });
                    Some(div().pr(track).h(height).child(button))
                })
                .collect()
        },
    );
    list_scrollbar(rows.h(area), &picker.scroll)
        .h(area)
        // The scrollbar consumes mouse-down before the dialog can reclaim focus.
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button == gpui_kit::MouseButton::Left
                && event.position.x >= viewport.bounds().right() - track
            {
                focus.focus(window, cx);
            }
        })
}
