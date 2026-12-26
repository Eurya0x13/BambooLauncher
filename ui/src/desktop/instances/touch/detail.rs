use super::super::panel::panel_rule;
use super::*;
use crate::design_system::sized_icon;
use crate::desktop::staging::{line_width, stage_button, stage_panel, units};
use gpui_kit::{Hsla, MouseButton};

impl AppShell {
    pub(in crate::desktop) fn instance_stage(
        &self,
        id: ItemId,
        wings: Wings,
        chrome: Layout,
        page: PageScaffold,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(instance) = self.library.instance(id) else {
            return div().size_full().child(page);
        };
        let s = wings.scale;
        let surface = palette(cx).surface;
        let controls = |left: f32, width: f32, lens: Option<f32>| {
            row()
                .absolute()
                .left(px(left))
                .bottom(px(Detail::BOTTOM * s))
                .w(px(width))
                .justify_center()
                .gap(units(Detail::GUTTER))
                .child(self.scene_lens(id, lens, cx))
                // The scene captures presses before a tap becomes a button click.
                // Only shield the control, leaving the rest of the scene draggable.
                .child(
                    div()
                        .flex()
                        .occlude()
                        .child(self.preview_toggle(surface, cx)),
                )
        };
        let stage = div().relative().size_full();

        // The page is left out, not reset. Its drafts and scroll positions live in the shell.
        if self.detail.preview {
            return stage.child(controls(0., chrome.width, None));
        }

        let gap = wings.gap(chrome.width);
        let strip = gap >= Detail::SCENE * s;
        let height = Detail::room((chrome.height - chrome.header) / s);
        let panel = stage_panel(cx)
            .absolute()
            .right(px(wings.inset))
            .top(px(Detail::TOP * s))
            .w(px(wings.right))
            .h(px(height * s))
            .flex()
            .flex_col()
            .pt(ui_length(SPACE_S2))
            .child(div().min_h_0().flex_1().child(page));

        stage
            .child(self.mobile_instance_rail(instance, wings, height, !strip, window, cx))
            .when(strip, |stage| {
                // The strip always names the camera view beside the way to the full scene.
                let lens = (gap < Detail::CONTROLS * s)
                    .then(|| gap / s - Detail::target(s) - Detail::GUTTER);
                stage.child(controls(wings.inset + wings.left, gap, lens))
            })
            .child(panel)
    }

    /// Opens the scene without its panels, or returns to the same view.
    fn preview_toggle(&self, base: Hsla, cx: &Context<Self>) -> Button {
        let open = self.detail.preview;
        let label = if open {
            tr_format!("返回{}", self.detail_view_title())
        } else {
            tr!("沉浸预览").to_owned()
        };
        let glyph = if open {
            IconName::Shrink
        } else {
            IconName::Maximize
        };
        let size = units(Detail::target(self.appearance.ui_scale()));
        let c = palette(cx);

        Button::animated("detail-preview", label, 180, move |f| {
            row()
                .justify_center()
                .size(size)
                .bg(base.blend(c.surface_hover.opacity(f.tint)))
                .g2(Curve::Control)
                .text_color(c.text)
                .child(sized_icon(glyph, ICON_INLINE))
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            if open {
                view.close_detail_preview(window, cx);
            } else {
                view.open_detail_preview(window, cx);
            }
        }))
    }

    /// Settings, tools and logs share the first navigation row and its moving marker.
    fn mobile_detail_sections(
        &self,
        inner: f32,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let tabs = [
            (DetailTab::Settings, tr!("设置")),
            (DetailTab::Tools, tr!("工具")),
            (DetailTab::Logs, tr!("日志")),
        ];
        let bounds = Detail::cells::<3>(inner);
        let goal = tabs
            .iter()
            .position(|(tab, _)| *tab == self.detail.tab)
            .map(|i| bounds[i]);
        let mut frame = self.detail.section_marker.frame(goal, px(0.), window, cx);
        frame.curve = Curve::Control;
        let mut c = palette(cx);
        c.text_muted = c.text;
        let marker = div()
            .absolute()
            .top_0()
            .left(units(frame.left))
            .w(units(frame.width))
            .h(units(height))
            .bg(c.text)
            .g2(frame.curve);

        let buttons = tabs.into_iter().enumerate().map(|(i, (tab, label))| {
            let active = self.detail.tab == tab;
            let slot = bounds[i];
            frame
                .button(("instance-section", i), label, slot, active, c, move |f| {
                    row()
                        .relative()
                        .top(px(f.icon_depth))
                        .w(units(slot[1]))
                        .h(units(height))
                        .justify_center()
                        .text_size(ui_length(TEXT_LABEL.size))
                        .font_weight(FontWeight::MEDIUM)
                        .child(div().min_w_0().truncate().child(label))
                })
                .on_click(cx.listener(move |view, _, w, cx| view.set_detail_tab(tab, w, cx)))
        });

        row()
            .relative()
            .gap(units(Detail::LINE))
            .child(marker)
            .children(buttons)
    }

    /// One card names the instance, launches it and lists its eight views.
    fn mobile_instance_rail(
        &self,
        instance: &Instance,
        wings: Wings,
        height: f32,
        toggle: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = instance.id;
        let c = palette(cx);
        let s = wings.scale;
        let inner = Detail::inner(wings.left / s);
        // The back row moves to the top bar when it fits. The navigation takes its height.
        let back = (!self.bar_names_page()).then(|| {
            let parent = self.detail_parent();
            Button::animated("back-from-instance", parent, 180, move |_| {
                row()
                    .gap(ui_length(SPACE_S1))
                    .h(ui_length(BUTTON_MEDIUM))
                    .text_size(ui_length(TEXT_H3.size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.text)
                    .child(sized_icon(IconName::ArrowLeft, ICON_COMPACT))
                    .child(parent)
            })
            .track_focus(&self.detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)))
        });
        let note = self.instance_download_button(id, cx);
        let failure = self.launch_error_button(id, cx);
        let extra_rows = usize::from(back.is_some())
            + usize::from(note.is_some())
            + usize::from(failure.is_some());
        let extra = extra_rows as f32 * f32::from(BUTTON_MEDIUM);
        let rail = Detail::rail(height, extra, toggle);

        // Shrink a long name before truncating it.
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let measured = line_width(&instance.name, TEXT_H1.size * s, &style, window);
        let reserved = if toggle {
            Detail::target(s) + Detail::GUTTER
        } else {
            0.
        };
        let available = (inner - reserved) * s - f32::from(STROKE_DIVIDER) * 2.;
        let title_size = fit_title(f32::from(TEXT_H1.size), available, measured);
        let title = div()
            .id("instance-heading")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(instance.name.clone())
            .w_full()
            .truncate()
            .text_size(ui_length(px(title_size)))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(ui_length(TEXT_H1.line_height))
            .child(instance.name.clone());
        let metadata = rail.metadata.then(|| {
            div()
                .w_full()
                .truncate()
                .text_color(c.text_muted)
                .text_size(ui_length(TEXT_LABEL.size))
                .line_height(ui_length(TEXT_LABEL.line_height))
                .child(format!(
                    "{} · {}",
                    instance.version,
                    instance.loader.label()
                ))
        });
        let heading = row()
            .w_full()
            .gap(units(Detail::GUTTER))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .child(title)
                    .children(metadata),
            )
            .when(toggle, |heading| {
                heading.child(self.preview_toggle(c.control_surface(), cx))
            });
        let overflow = Button::animated("instance-overflow", tr!("更多操作"), 180, move |f| {
            row()
                .justify_center()
                .size(ui_length(METRIC_TOUCH_LAUNCH))
                .bg(c.control_surface().blend(c.surface_hover.opacity(f.tint)))
                .g2(Curve::Control)
                .child(sized_icon(IconName::Ellipsis, ICON_INLINE))
        });
        let more = self.instance_actions(instance, overflow, cx.weak_entity(), MouseButton::Left);
        let (label, blocked) = self.launch_state(id);
        let launch = stage_button(
            "detail-launch",
            label,
            IconName::Play,
            (c.accent, c.on_accent),
            !blocked,
            cx,
        )
        .on_click(cx.listener(move |view, _, w, cx| view.launch_game(id, w, cx)));
        let controls = row()
            .w_full()
            .mt(ui_length(SPACE_S2))
            .gap(ui_length(SPACE_TIGHT))
            .child(div().min_w_0().flex_1().child(launch))
            .child(more);
        let detail = column()
            .w_full()
            .gap_0()
            .items_start()
            .children(back)
            .child(heading)
            .child(controls)
            .children(note)
            .children(failure);

        let pairs = [
            [ResourceKind::World, ResourceKind::Texture],
            [ResourceKind::Shader, ResourceKind::Data],
        ];
        let cell = Detail::cells::<2>(inner)[0][1];
        // Put counts on a second line for long translations. Measure the widest count,
        // so installing one more file cannot rearrange the navigation.
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let text = TEXT_LABEL.size * s;
        let count = line_width("99+", text, &style, window);
        let free = (cell - 2. * logical::SPACE_S2 - logical::SPACE_S1) * s - count;
        let stacked = pairs
            .iter()
            .flatten()
            .any(|kind| line_width(kind.label(), text, &style, window) > free);

        let mods =
            self.mobile_content_view(instance, ResourceKind::Mod, (inner, rail.row), false, cx);
        let navigation = column()
            .w_full()
            .mt(ui_length(SPACE_S2))
            .gap(units(Detail::LINE))
            .child(self.mobile_detail_sections(inner, rail.row, window, cx))
            .child(panel_rule(cx))
            .child(mods)
            .children(pairs.map(|pair| {
                row().gap(units(Detail::LINE)).children(pair.map(|kind| {
                    self.mobile_content_view(instance, kind, (cell, rail.row), stacked, cx)
                }))
            }));

        stage_panel(cx)
            .absolute()
            .left(px(wings.inset))
            .top(px(Detail::TOP * s))
            .w(px(wings.left))
            .h(px(rail.height * s))
            .flex()
            .flex_col()
            .p(units(Detail::EDGE))
            .child(
                div()
                    .id("detail-actions")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(detail.child(navigation)),
            )
    }

    /// A content category with its installed count. Only the current view is filled.
    fn mobile_content_view(
        &self,
        instance: &Instance,
        kind: ResourceKind,
        size: (f32, f32),
        stacked: bool,
        cx: &Context<Self>,
    ) -> Button {
        let mods = kind == ResourceKind::Mod;
        let (count, selected) = if mods {
            (instance.mods.len(), self.detail.tab == DetailTab::Mods)
        } else {
            (
                instance.content_summary(kind).0,
                self.detail.tab == DetailTab::Content && self.detail.content.kind == kind,
            )
        };
        let label = kind.label();
        let updates = mods
            .then(|| instance.available_mod_updates())
            .unwrap_or_default();
        let notice = (updates > 0).then(|| tr_format!("{} 项更新", updates));
        let name = if let Some(notice) = &notice {
            format!("{label} · {count} · {notice}")
        } else {
            format!("{label} · {count}")
        };
        let c = palette(cx);

        Button::animated(("detail-kind", kind as usize), name, 180, move |f| {
            let press = f.tint.max(f.depth.clamp(0., 1.));
            let (fill, ink, dim) = if selected {
                (c.text, c.canvas, c.canvas.opacity(0.7))
            } else {
                let fill = c.surface.blend(c.surface_hover.opacity(press));
                (fill, c.text, c.text_muted)
            };
            let number = div()
                .flex_shrink_0()
                .text_color(dim)
                .child(bamboo_ui_instances::rows::CardCounts::display(count));
            let text = div().min_w_0().truncate().child(label);
            // The rounded fill is a layer of its own, so it must precede the text.
            let face = if stacked { column() } else { row() }
                .w(units(size.0))
                .h(units(size.1))
                .px(ui_length(SPACE_S2))
                .bg(fill)
                .g2(Curve::Control)
                .text_color(ink)
                .font_weight(FontWeight::MEDIUM);

            if stacked {
                face.gap_0()
                    .justify_center()
                    .text_size(ui_length(TEXT_CAPTION.size))
                    .line_height(ui_length(TEXT_CAPTION.line_height))
                    .child(text)
                    .child(number)
            } else {
                face.gap(ui_length(SPACE_S1))
                    .text_size(ui_length(TEXT_LABEL.size))
                    .line_height(ui_length(TEXT_LABEL.line_height))
                    // A long update notice gives way before the category name does.
                    .child(if notice.is_some() {
                        text.flex_shrink_0()
                    } else {
                        text.flex_1()
                    })
                    .children(notice.clone().map(|notice| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_size(ui_length(TEXT_CAPTION.size))
                            .text_color(dim)
                            .child(notice)
                    }))
                    .child(number)
            }
        })
        .focus_curve(Curve::Control)
        .selected_in_content(selected)
        .on_click(cx.listener(move |view, _, window, cx| {
            if mods {
                view.set_detail_tab(DetailTab::Mods, window, cx);
            } else {
                view.open_content_category(kind, window, cx);
            }
        }))
    }

    /// On narrow windows keep launch and the six sections in the header. The
    /// regular footer would take the last visible list row above a keyboard.
    pub(in crate::desktop::instances) fn mobile_inline_detail(
        &self,
        instance: &Instance,
        layout: WorkspaceLayout,
        safe_height: gpui_kit::Pixels,
        back: Button,
        tabs: impl IntoElement,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let id = instance.id;
        let (label, blocked) = self.launch_state(id);
        let launch = Button::icon_only("detail-launch", label, IconName::Play)
            .variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(blocked))
            .on_click(cx.listener(move |v, _, window, cx| v.launch_game(id, window, cx)));
        let trigger = Button::icon_only("instance-overflow", tr!("更多操作"), IconName::Ellipsis)
            .variant(ButtonVariant::Ghost);
        let more = self.instance_actions(instance, trigger, cx.weak_entity(), MouseButton::Left);
        let actions = row()
            .gap(SPACE_S1)
            .children(self.instance_download_button(id, cx))
            .children(self.launch_error_button(id, cx))
            .child(launch)
            .child(more);
        let padding = if safe_height < px(260.) {
            px(0.)
        } else {
            SPACE_S1
        };
        let mut page = PageScaffold::new(("instance-detail", id), instance.name.clone(), SPACE_S3)
            .header_padding(padding, padding)
            .track_scroll(&self.detail.scroll)
            .actions(actions)
            .toolbar(tabs);
        if !self.bar_names_page() {
            page.place_back(back);
        }
        let wings = Wings {
            left: 0.,
            right: f32::from(layout.width),
            scale: self.appearance.ui_scale(),
            inset: 0.,
        };

        self.instance_panel_body(page, instance, wings, f32::from(safe_height), cx)
    }
}
