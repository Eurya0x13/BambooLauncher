use super::super::panel::{PANEL_INSET, panel_rule};
use super::*;
use crate::design_system::sized_icon;
use crate::desktop::{
    staging::{face, line_width, stage_button, stage_panel, units},
    widgets::kind_icon,
};
use gpui_kit::MouseButton;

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
        let gap = wings.gap(chrome.width);
        let room = (chrome.height - chrome.header - 32. * s).max(1.);
        let height = room / s + 6.;
        let side = column()
            .id("instance-column")
            .occlude()
            .absolute()
            .left(px(wings.inset))
            .top(px(6. * s))
            .w(px(wings.left))
            .h(px(room + 6. * s))
            .gap_0()
            .child(
                div()
                    .id("detail-actions")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.mobile_instance_column(instance, wings, height, window, cx)),
            );
        let panel = stage_panel(cx)
            .absolute()
            .right(px(wings.inset))
            .top(px(6. * s))
            .w(px(wings.right))
            .h(px(room + 6. * s))
            .flex()
            .flex_col()
            .pt(ui_length(SPACE_S2))
            .child(self.mobile_detail_tabs(wings.right / s, window, cx))
            .child(div().min_h_0().flex_1().child(page));

        div()
            .relative()
            .size_full()
            .child(side)
            .when(gap >= Detail::SCENE * s, |body| {
                body.child(
                    div()
                        .absolute()
                        .left(px(wings.inset + wings.left))
                        .bottom(px(20. * s))
                        .w(px(gap))
                        .flex()
                        .justify_center()
                        .child(self.scene_lens(id, cx)),
                )
            })
            .child(panel)
    }

    fn mobile_detail_tabs(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let tabs = [
            (DetailTab::Settings, tr!("设置")),
            (DetailTab::Tools, tr!("工具")),
            (DetailTab::Logs, tr!("日志")),
        ];
        let gap = f32::from(SPACE_S1);
        let bounds = Detail::sections(width - 2. * PANEL_INSET, gap);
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
            .left(units(frame.left))
            .w(units(frame.width))
            .h(ui_length(BUTTON_MEDIUM))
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
                        .h(ui_length(BUTTON_MEDIUM))
                        .justify_center()
                        .text_size(ui_length(TEXT_ACTION.size))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label)
                })
                .on_click(cx.listener(move |view, _, w, cx| view.set_detail_tab(tab, w, cx)))
        });

        column()
            .flex_shrink_0()
            .px(units(PANEL_INSET))
            .gap(ui_length(SPACE_TIGHT))
            .child(
                row()
                    .relative()
                    .gap(units(gap))
                    .child(marker)
                    .children(buttons),
            )
            .child(panel_rule(cx))
    }

    fn mobile_instance_column(
        &self,
        instance: &Instance,
        wings: Wings,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = instance.id;
        let c = palette(cx);
        let width = wings.left / wings.scale;
        // The back row moves to the top bar when it fits. The tiles take its height.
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
        let controls_height = extra_rows as f32 * f32::from(BUTTON_MEDIUM);
        let tiles = Detail::tiles(height - controls_height);

        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let measured = line_width(&instance.name, px(27. * wings.scale), &style, window);
        let title_size = (27. * (wings.left - 2.) / measured.max(1.)).clamp(20., 27.);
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
        let metadata = format!("{} · {}", instance.version, instance.loader.label());
        let overflow = Button::animated("instance-overflow", tr!("更多操作"), 180, move |f| {
            row()
                .justify_center()
                .size(ui_length(METRIC_TOUCH_LAUNCH))
                .bg(c.surface.blend(c.surface_hover.opacity(f.tint)))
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
            .mt(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_TIGHT))
            .child(div().min_w_0().flex_1().child(launch))
            .child(more);
        let detail = column()
            .w_full()
            .gap_0()
            .items_start()
            .children(back)
            .child(title)
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(ui_length(TEXT_BODY.size))
                    .line_height(ui_length(TEXT_BODY.line_height))
                    .child(metadata),
            )
            .child(controls)
            .children(note)
            .children(failure);

        let size = ((width - Detail::GUTTER) * 0.5, tiles.primary);
        let primary = [ResourceKind::Mod, ResourceKind::World];
        let secondary = [
            ResourceKind::Texture,
            ResourceKind::Shader,
            ResourceKind::Data,
        ];
        let caption = TEXT_CAPTION.size * wings.scale;
        let style = window.text_style();
        let wrap = secondary.iter().any(|kind| {
            line_width(kind.label(), caption, &style, window) > width * wings.scale / 3.
        });
        let strip = row()
            .w_full()
            .gap_0()
            .bg(c.surface)
            .g2(Curve::Panel)
            .children(secondary.map(|kind| {
                self.mobile_content_tile(instance, kind, (width / 3., tiles.secondary), wrap, cx)
            }));

        detail.child(
            column()
                .w_full()
                .mt(units(tiles.top))
                .gap(units(Detail::GUTTER))
                .child(row().gap(units(Detail::GUTTER)).children(
                    primary.map(|kind| self.mobile_content_tile(instance, kind, size, false, cx)),
                ))
                .child(strip),
        )
    }

    fn mobile_content_tile(
        &self,
        instance: &Instance,
        kind: ResourceKind,
        size: (f32, f32),
        wrap: bool,
        cx: &Context<Self>,
    ) -> Button {
        let mods = kind == ResourceKind::Mod;
        let primary = mods || kind == ResourceKind::World;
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
        let name = if updates > 0 {
            format!("{label} · {count} · {}", tr_format!("{} 项更新", updates))
        } else {
            format!("{label} · {count}")
        };

        face(
            ("detail-kind", kind as usize),
            name,
            size,
            selected,
            cx,
            move |ink, dim, _| {
                let number = bamboo_ui_instances::rows::CardCounts::display(count);
                let value = div()
                    .text_size(ui_length(if primary {
                        TEXT_CARD_TITLE.size
                    } else {
                        TEXT_ACTION.size
                    }))
                    .line_height(ui_length(if primary {
                        TEXT_BODY.line_height
                    } else {
                        TEXT_CAPTION.line_height
                    }))
                    .font_weight(FontWeight::MEDIUM)
                    .child(number);
                if !primary {
                    return column()
                        .gap_0()
                        .items_center()
                        .justify_center()
                        .child(value)
                        .child(
                            div()
                                .text_center()
                                .when(wrap, |el| el.h(ui_length(METRIC_SECTION_LABEL)))
                                .text_size(ui_length(TEXT_CAPTION.size))
                                .line_height(ui_length(TEXT_MICRO.line_height))
                                .child(label),
                        );
                }

                let icon = div()
                    .text_color(ink)
                    .child(sized_icon(kind_icon(kind), ICON_SMALL));
                column()
                    .gap_0()
                    .justify_between()
                    .px(ui_length(SPACE_S2))
                    .py(ui_length(SPACE_S2))
                    .child(row().gap_0().justify_between().child(icon).child(value))
                    .child(
                        row()
                            .gap_0()
                            .justify_between()
                            .text_size(ui_length(TEXT_LABEL.size))
                            .line_height(ui_length(TEXT_LABEL.line_height))
                            .font_weight(FontWeight::MEDIUM)
                            .child(div().min_w_0().truncate().child(label))
                            .when(updates > 0, |r| {
                                r.child(
                                    div()
                                        .text_color(dim)
                                        .child(sized_icon(IconName::ArrowUp, ICON_INLINE)),
                                )
                            }),
                    )
            },
        )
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
