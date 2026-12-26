#[cfg(target_os = "android")]
mod table;
#[cfg(target_os = "android")]
pub(super) use table::Tablet;

use super::*;
use crate::design_system::{Continuous, Curve};
use crate::desktop::staging::subtle_material;
use bamboo_ui_home::thumbnail::Thumbnail;
use gpui_kit::{ScrollEvent, linear_color_stop, linear_gradient};

impl AppShell {
    pub(super) fn import_home(&self, cx: &Context<Self>) -> AnyElement {
        let button = Button::labeled_icon("home-import", tr!("导入"), IconName::Download)
            .variant(ButtonVariant::Ghost)
            .padding(SPACE_S3, SPACE_S2);
        self.dropdown("home-import-menu", popup::Menu::Import, move |_| button, cx)
    }

    fn choose_home_tile(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if active_tile_press(self.home.pressed, id, Instant::now()).is_some() {
            return;
        }

        if self.home_current().is_some_and(|item| item.id == id) {
            self.open_home_detail(id, window, cx);
        } else {
            self.page_focus.focus(window, cx);
            self.select_home_instance(id, cx);
        }
    }

    #[cfg(not(target_os = "android"))]
    fn recent_header(&self, m: Layout, cx: &Context<Self>) -> Div {
        let narrow = m.inner() < 690. * m.scale;
        row()
            .h(px(m.desktop_tools))
            .flex_none()
            .w_full()
            .justify_between()
            .child(
                div()
                    .text_size(
                        (if narrow {
                            TEXT_CARD_TITLE.size
                        } else {
                            TEXT_H2.size
                        }) * m.scale,
                    )
                    .line_height(TEXT_H2.line_height * m.scale)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("最近游玩")),
            )
            .child(
                Button::new("home-all-instances", tr!("查看全部"))
                    .variant(ButtonVariant::Ghost)
                    // Focus returning from creation needs a target on a populated page.
                    .track_focus(&self.home_create_focus)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.clear_instance_filters(window, cx);
                        view.navigate(Route::Instances, window, cx);
                    })),
            )
    }

    fn phone_recent_header(&self, m: Layout, vacant: bool, cx: &Context<Self>) -> Div {
        let c = self.home.lighting.frame.colors;
        let link = |id: &'static str, label: &'static str, add: bool| {
            Button::animated(id, label, crate::design_system::ICON_HOVER_MS, move |f| {
                let content = row()
                    .relative()
                    .top(px(f.icon_depth))
                    .gap(SPACE_S1 * m.scale)
                    .text_size(TEXT_LABEL.size * m.scale)
                    .line_height(TEXT_LABEL.line_height * m.scale)
                    .when(add, |row| {
                        row.child(crate::design_system::action_glyph(
                            IconName::Plus,
                            ICON_COMPACT * m.scale,
                            f,
                        ))
                    })
                    .child(label);

                tool_surface(c, f, false)
                    .h(px(m.desktop_tools))
                    .min_w(CONTROL_ANDROID_MIN_TARGET_DP * m.scale)
                    .px(SPACE_S2 * m.scale)
                    .child(content)
            })
            .layout_scale((m.desktop_tools / f32::from(BUTTON_MEDIUM)).min(1.))
        };
        let create = link("home-new-instance", tr!("新建"), true)
            .track_focus(&self.home_create_focus)
            .on_click(cx.listener(|view, _, window, cx| view.open_create(window, cx)));
        let all = link("home-all-instances", tr!("查看全部"), false).on_click(cx.listener(
            |view, _, window, cx| {
                view.clear_instance_filters(window, cx);
                view.navigate(Route::Instances, window, cx);
            },
        ));

        row()
            .h(px(m.desktop_tools))
            .flex_none()
            .w_full()
            .gap(SPACE_S1 * m.scale)
            .text_size(TEXT_BODY.size * m.scale)
            .font_weight(FontWeight::MEDIUM)
            .child(div().flex_1().min_w_0().truncate().child(tr!("最近游玩")))
            // An empty slot already offers this below.
            .children((!vacant).then_some(create))
            .child(all)
    }

    fn shelf_end(&self, add: bool, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let c = self.home.lighting.frame.colors;
        let (id, label, glyph) = if add {
            ("home-new-instance", tr!("添加"), IconName::Plus)
        } else {
            ("home-all-instances", tr!("全部实例"), IconName::LayoutGrid)
        };
        let button = Button::animated(id, label, 400, move |f| {
            let rotation = if add { 90. * f.icon_hover } else { 0. };
            let scale = if cfg!(target_os = "android") {
                1. + 0.08 * f.hover - 0.2 * f.depth
            } else {
                f.icon_scale() + 0.08 * f.icon_hover
            };

            column()
                .relative()
                .top(px(f.icon_depth))
                .gap(SPACE_S1)
                .justify_center()
                .items_center()
                .h(px(height - 2.))
                .w(px(width - 2.))
                .text_size(TEXT_CAPTION.size)
                .line_height(TEXT_CAPTION.line_height)
                .bg(if cfg!(target_os = "android") {
                    c.surface_selected.opacity(f.hover)
                } else {
                    c.surface_hover.opacity(f.hover)
                })
                .g2(Curve::Control)
                .text_color(if add { c.accent } else { c.text_muted })
                .child(effects::glyph(glyph, 21., rotation, scale))
                .child(label)
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            if add {
                view.open_create(window, cx);
            } else {
                view.navigate(Route::Instances, window, cx);
            }
        }));
        let button = if add {
            button.track_focus(&self.home_create_focus)
        } else {
            button
        };
        row()
            .gap_0()
            .flex_none()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(button)
            .when(cfg!(target_os = "android"), |el| {
                el.child(divider(height * 0.66, c.border).absolute().when_else(
                    add,
                    |d| d.left_0(),
                    |d| d.right_0(),
                ))
            })
    }

    pub(super) fn home_shelf(
        &mut self,
        m: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = self.home.lighting.frame.colors;
        let ids: Vec<ItemId> = self.matched(cx).into_iter().map(|i| i.id).collect();
        let chosen = self.home_current().map(|i| i.id);
        let count = ids.len();
        let has_instances = !self.library.instances.is_empty();
        let selected = ids.iter().position(|id| Some(*id) == chosen);
        let mini = m.pocket;
        let android = cfg!(target_os = "android");
        let mut rail = column().gap_0().w_full().when(android && !m.phone, |el| {
            el.border_t(px(1.)).border_color(c.border)
        });
        if m.phone && has_instances {
            let vacant = m.recent_grid(count).1 > count;
            rail = rail.child(self.phone_recent_header(m, vacant, cx));
        }
        #[cfg(not(target_os = "android"))]
        if !mini {
            rail = rail.child(self.recent_header(m, cx));
        }
        #[cfg(target_os = "android")]
        if !mini && let Some(tablet) = self.home.tablet.as_deref() {
            rail = rail.child(tablet.header(self, m, count, window, cx));
            if tablet.show_list(m) && count > 0 {
                let table = row()
                    .h(px(m.shelf - 1.))
                    .gap_0()
                    .w_full()
                    .flex_none()
                    .child(tablet.rows(self, ids, selected, m, window, cx));
                return self.finish_shelf(rail.child(table), m, cx);
            }
        }

        let ends = mini && !m.phone && has_instances;
        let start = if ends { 70. } else { 0. };
        let end = if ends { 59. } else { 0. };
        let width = (m.inner() - start - end).max(1.);
        let (columns, slots) = m.recent_grid(count);
        // A turn of the device changes both cell size and the visible columns.
        // Reposition in the new coordinates without replaying selection motion.
        let grid_size = Some((width, columns));
        if self.home.grid_size != grid_size {
            self.home.grid_size = grid_size;
            self.home.pan = None;
            self.home.mark = None;
        }

        let gap = if m.phone {
            logical::SPACE_S2 * m.scale
        } else {
            0.
        };
        let cell = (width + gap) / columns as f32;
        let tile_width = cell - gap;
        let track_width = if slots > columns {
            slots as f32 * cell - gap
        } else {
            width
        };
        let h = if m.phone { m.shelf } else { m.shelf - 1. };
        let scroll = self.home.scroll.clone();
        let content = if count == 0 {
            let message = if has_instances {
                tr!("尚无游玩记录")
            } else {
                tr!("还没有实例。可以新建实例或下载整合包。")
            };
            let empty = row()
                .flex_1()
                .h(px(h))
                .justify_center()
                .text_color(c.text_muted);
            #[cfg(target_os = "android")]
            let empty = self.empty_recent(empty, message, cx);
            #[cfg(not(target_os = "android"))]
            let empty = empty.child(message);
            empty.into_any_element()
        } else {
            let mut items = row()
                .h(px(h))
                .w(px(track_width))
                .gap_0()
                .relative()
                .flex_none()
                .items_start();
            if let Some(index) = selected {
                let now = Instant::now();
                let goal = index as f32;
                let animate = self.home.mark.is_some() && !cx.reduce_motion();
                let duration = if animate {
                    Duration::from_millis(if android { 430 } else { 260 })
                } else {
                    Duration::ZERO
                };
                if self.home.mark.is_none_or(|mark| mark.target() != goal) {
                    let last = self.home.mark.unwrap_or(Spring::rest(goal, now));
                    self.home.mark = Some(last.aim(goal, now, duration));

                    let x = -f32::from(scroll.offset().x);
                    let left = goal * cell;
                    let mut target = x;
                    if left < x - 1. || left + tile_width > x + width + 1. {
                        target = left - (width - tile_width) * 0.5;
                    }
                    let target = target.clamp(0., (track_width - width).max(0.));
                    let track = self.home.pan.unwrap_or(Spring::rest(x, now));
                    self.home.pan = Some(track.aim(target, now, duration));
                }

                if let Some(pan) = self.home.pan {
                    if pan.moving(now) && !cx.reduce_motion() {
                        window.request_animation_frame();
                        scroll.set_offset(point(px(-pan.position(now)), px(0.)));
                    } else {
                        scroll.set_offset(point(px(-pan.target()), px(0.)));
                        self.home.pan = None;
                    }
                }

                if !android && cx.reduce_motion() {
                    self.home.mark = Some(Spring::rest(goal, now));
                }
                let mark = self.home.mark.unwrap();
                let x = if !cx.reduce_motion() && mark.moving(now) {
                    window.request_animation_frame();
                    mark.position(now) * cell
                } else {
                    mark.target() * cell
                };
                items = items.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top_0()
                        .w(px(tile_width))
                        .h(px(h))
                        .when_else(
                            android && !m.phone,
                            |el| {
                                el.bg(linear_gradient(
                                    180.,
                                    linear_color_stop(c.accent.opacity(0.), 0.),
                                    linear_color_stop(c.accent.opacity(0.105), 1.),
                                ))
                                .g2(Curve::Top)
                                .border_b(px(3.))
                                .border_color(c.accent)
                            },
                            |el| {
                                el.bg(c.surface_selected).g2(if m.phone {
                                    Curve::Panel
                                } else {
                                    Curve::Control
                                })
                            },
                        ),
                );
            } else {
                self.home.mark = None;
                self.home.pan = None;
            }

            // The recent history is bounded. Empty slots are decoration, not model entries.
            for index in 0..slots {
                let item = ids.get(index).and_then(|id| self.library.instance(*id));
                let tile = if let Some(item) = item {
                    self.landscape_tile(item, Some(item.id) == chosen, tile_width, h, m, window, cx)
                        .into_any_element()
                } else if m.phone && index == count {
                    self.create_tile(m, tile_width, h, cx).into_any_element()
                } else {
                    vacant_tile(m, tile_width, h, c.text_muted).into_any_element()
                };
                let start = progress(
                    Some(self.home.shelf),
                    (index as f32 * 44.).min(170.),
                    420.,
                    window,
                    cx,
                );
                items = items.child(
                    lift(start)
                        .flex_none()
                        .w(px(if index + 1 == slots { tile_width } else { cell }))
                        .h(px(h))
                        .when(android && index > 0 && !mini, |el| {
                            el.border_l(px(1.)).border_color(c.border)
                        })
                        .child(tile),
                );
            }
            div()
                .id("home-shelf")
                .w(px(width))
                .flex_none()
                .h(px(h))
                .track_scroll(&scroll)
                .when(!m.phone || count > columns, |el| el.overflow_x_scroll())
                .on_scroll(cx.listener(move |view, e: &ScrollEvent, _, cx| {
                    view.home.pan = None;
                    if e.source == gpui_kit::ScrollSource::Pointer && count > columns {
                        let delta = e.delta.pixel_delta(px(cell / 3.));
                        if delta.x.abs() < delta.y.abs() {
                            let x = (scroll.offset().x + delta.y)
                                .clamp(px(width - track_width), px(0.));
                            scroll.set_offset(point(x, px(0.)));
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }
                }))
                .child(items)
                .into_any_element()
        };
        let rail = rail.child(
            row()
                .h(px(h))
                .gap_0()
                .w_full()
                .flex_none()
                .when(ends, |el| el.child(self.shelf_end(false, start, h, cx)))
                .child(content)
                .when(ends, |el| el.child(self.shelf_end(true, end, h, cx))),
        );
        self.finish_shelf(rail, m, cx)
    }

    fn finish_shelf(&self, rail: Div, m: Layout, cx: &Context<Self>) -> Div {
        rail.when(m.footer && self.home_current().is_some(), |el| {
            el.child(self.shelf_legend(cx))
        })
    }

    fn shelf_legend(&self, cx: &Context<Self>) -> Div {
        let colors = self.home.lighting.frame.colors;
        let android = cfg!(target_os = "android");
        let scale = if android {
            1.
        } else {
            self.appearance.ui_scale()
        };
        let key = |glyph| {
            div()
                .size(METRIC_RECENT_ICON * scale)
                .flex()
                .justify_center()
                .items_center()
                .when_else(
                    android,
                    |el| el.border_1().border_color(colors.border),
                    |el| el.bg(colors.surface_hover),
                )
                .g2(Curve::Chip)
                .child(effects::glyph(glyph, 13., 0., 1.))
        };
        row()
            .w_full()
            // Desktop separates the legend with spacing alone.
            .when_else(
                android,
                |row| {
                    row.mt(SPACE_S3)
                        .pt(SPACE_S4)
                        .border_t(px(1.))
                        .border_color(colors.border)
                },
                |row| row.mt(SPACE_S5 * scale),
            )
            .gap(SPACE_S2)
            .text_color(colors.text_muted)
            .text_size(TEXT_CAPTION.size * scale)
            .child(
                row()
                    .gap(SPACE_S1)
                    .child(key(IconName::ChevronLeft))
                    .child(key(IconName::ChevronRight)),
            )
            .child(tr!("切换实例"))
            .child(div().ml(SPACE_S4).child(key(IconName::CornerDownLeft)))
            .child(tr!("启动游戏"))
            .child(div().flex_1())
            .when(self.home.scene.read(cx).available(), |row| {
                row.child(effects::glyph(IconName::Hand, 16., 0., 1.))
                    .child(tr!("拖动旋转 · 点击小动物或木屋靠近"))
            })
    }

    /// The first free slot of a phone shelf creates the next instance.
    fn create_tile(&self, m: Layout, width: f32, height: f32, cx: &Context<Self>) -> Button {
        let c = self.home.lighting.frame.colors;
        let label = tr!("新建实例");

        Button::animated("home-new-instance", label, 300, move |f| {
            let fill = c.surface.blend(c.surface_hover.opacity(f.tint));
            subtle_material(column(), fill, 1., c)
                .relative()
                .top(px(f.icon_depth))
                .w(px(width))
                .h(px(height))
                .items_center()
                .justify_center()
                .gap(SPACE_S1 * m.scale)
                .text_size(TEXT_LABEL.size * m.scale)
                .line_height(TEXT_LABEL.line_height * m.scale)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.accent)
                .child(crate::design_system::action_glyph(
                    IconName::Plus,
                    ICON_MEDIUM * m.scale,
                    f,
                ))
                .child(label)
        })
        .focus_inside(Curve::Panel)
        .track_focus(&self.home_create_focus)
        .on_click(cx.listener(|view, _, window, cx| view.open_create(window, cx)))
    }

    fn landscape_tile(
        &self,
        item: &Instance,
        selected: bool,
        w: f32,
        h: f32,
        m: Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let c = self.home.lighting.frame.colors;
        let mini = m.pocket;
        let id = item.id;
        let scene = landscape(item);
        let stamp = self
            .home
            .pressed
            .filter(|(key, _)| *key == id)
            .map(|(_, t)| t);
        let (mark, tick) = effects::sign(stamp, window, cx);
        let more = (!mini).then(|| self.home_more(item, cx));
        let dark = night(cx);
        let amount = self.home.lighting.frame.thumbnail;
        let thumb = recent_art_height(m, h);
        let android = cfg!(target_os = "android");
        let title = div()
            .w_full()
            .when_else(
                android || mini,
                |el| el.truncate(),
                |el| el.max_h(METRIC_RECENT_TITLE * m.scale).overflow_hidden(),
            )
            .text_center()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(
                if mini {
                    TEXT_LABEL.size
                } else if m.stacked {
                    TEXT_BODY.size
                } else {
                    TEXT_CARD_TITLE.size
                } * m.scale,
            )
            .line_height(
                if mini && !android {
                    TEXT_COMPACT.line_height
                } else {
                    TEXT_LABEL.line_height
                } * m.scale,
            )
            .text_color(if selected { c.accent } else { c.text })
            .child(item.name.clone());
        let version = format!("{} · {}", item.version, item.loader.label());
        let badge_side = px(if mini { 20. } else { 30. } * m.scale);
        let badge = crate::desktop::instance_icons::landscape_badge(item, badge_side, cx);
        let button = Button::animated(("home-instance", id), item.name.clone(), 540, move |f| {
            let over = f.hover;
            let depth = f.depth.clamp(0., 1.);
            let y = -4. * over * (1. - depth) + depth;
            let scale = 1. + 0.05 * over * (1. - depth) - 0.013 * depth;
            let width = if m.phone {
                (w - 6.).min(100. * m.scale)
            } else {
                w - 1. - if mini { 6. } else { 20. }
            };
            let shade = thumb.min(width) * 0.69 * (1. - 0.14 * over);
            let art = div()
                .relative()
                .w(px(width))
                .h(px(thumb))
                .when(m.phone, |el| el.mt(SPACE_MICRO * m.scale))
                .flex_none()
                .child(
                    div()
                        .absolute()
                        .left(px((width - shade) * 0.5))
                        .bottom(px(thumb * 0.07))
                        .w(px(shade))
                        .h(METRIC_METER_COMPACT)
                        .shadow(vec![shadow(
                            c.shadow.opacity(0.27 - 0.10 * over),
                            0.,
                            thumb * 0.16,
                            thumb * 0.028,
                        )]),
                )
                .child(miniature(id, scene, dark, amount, scale, y))
                .children(badge.map(|badge| badge.right(px(((width - thumb) * 0.5).max(0.)))));

            column()
                .relative()
                .h(px(h))
                .w_full()
                .items_center()
                .overflow_hidden()
                .gap_0()
                .px(if mini { SPACE_S1 } else { SPACE_COMPACT })
                .when(!selected && m.phone, |el| {
                    let fill = c.surface.blend(c.surface_hover.opacity(f.tint));
                    subtle_material(el, fill, 1., c)
                })
                .when(!selected && !m.phone, |el| {
                    el.bg(c.surface_hover.opacity(f.tint)).g2(if android {
                        Curve::Top
                    } else {
                        Curve::Control
                    })
                })
                .child(art)
                .child(
                    div()
                        .w_full()
                        .mt(if mini { SPACE_S0 } else { SPACE_S1 })
                        .child(title),
                )
                .when(!mini || m.phone, |el| {
                    el.child(
                        div()
                            .w_full()
                            .text_center()
                            .truncate()
                            .mt(if m.phone { SPACE_S0 } else { SPACE_S1 })
                            .text_size(TEXT_LABEL.size * m.scale)
                            .line_height(
                                if mini {
                                    TEXT_CAPTION.line_height
                                } else {
                                    TEXT_COMPACT.line_height
                                } * m.scale,
                            )
                            .text_color(c.text_muted)
                            .child(version),
                    )
                })
                .when(selected, |el| {
                    let size = if m.phone { 13. * m.scale } else { 20. };
                    let side = size * (0.68 + mark * 0.32);
                    let inset = (size - side) * 0.5;
                    let (x, y) = if m.phone {
                        (7. * m.scale, 7. * m.scale)
                    } else if mini {
                        (4., 6.)
                    } else {
                        (12., 11.)
                    };

                    el.child(
                        row()
                            .absolute()
                            .left(px(x + inset))
                            .top(px(y + inset + 5. * (1. - mark)))
                            .opacity(mark.clamp(0., 1.))
                            .justify_center()
                            .size(px(side))
                            .when_else(
                                mini && !m.phone,
                                |d| d.text_color(c.accent),
                                |d| {
                                    d.bg(c.accent)
                                        .g2(if m.phone { Curve::Thumb } else { Curve::Chip })
                                        .text_color(c.on_accent)
                                },
                            )
                            .child(effects::check(side * 0.7, tick)),
                    )
                })
                .when_some(more, |el, more| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .right(px(5.))
                            .opacity((over * 1.4).min(1.))
                            .child(more),
                    )
                })
        })
        .full_width()
        .when(android, |button| {
            button.focus_inside(if m.phone { Curve::Panel } else { Curve::Top })
        })
        .selected_in_content(selected)
        .on_click(cx.listener(move |view, _, window, cx| {
            view.choose_home_tile(id, window, cx);
        }));
        div()
            .w(px(if m.phone { w } else { w - 1. }))
            .h(px(h))
            .id(("home-tile", id))
            .child(self.home_context(item.id, button, cx))
    }

    fn home_more(&self, item: &Instance, cx: &Context<Self>) -> AnyElement {
        let c = self.home.lighting.frame.colors;
        let trigger =
            Button::animated(("home-more", item.id), tr!("更多操作"), 200, move |f| {
                row()
                    .size(METRIC_AVATAR_SMALL)
                    .justify_center()
                    .bg(if cfg!(target_os = "android") {
                        c.surface_raised.opacity(f.hover)
                    } else {
                        c.surface_hover.opacity(f.hover)
                    })
                    .g2(Curve::Control)
                    .text_color(c.text_muted.blend(c.accent.opacity(f.hover)))
                    .child(effects::glyph(IconName::Ellipsis, 17., 0., f.icon_scale()))
            })
            .layout_scale(0.8);

        self.dropdown(
            ("instance-more", item.id),
            popup::Menu::Instance(item.id),
            move |_| trigger,
            cx,
        )
    }
}

/// A fixed canvas keeps both theme variants and the pointer target aligned.
fn recent_art_height(m: Layout, h: f32) -> f32 {
    if m.phone {
        // The last line keeps a small margin inside the card's lower edge.
        let labels = TEXT_LABEL.line_height + TEXT_CAPTION.line_height + SPACE_TIGHT;
        (h - f32::from(labels) * m.scale).max(logical::METRIC_RECENT_ART_COMPACT_MIN * m.scale)
    } else if m.pocket {
        h * 0.71
    } else {
        (h - logical::METRIC_RECENT_LABEL_AREA * m.scale).max(logical::METRIC_RECENT_ART_MIN)
    }
}

/// An unoccupied island base, drawn without a thumbnail, hitbox or loading animation.
fn vacant_tile(m: Layout, width: f32, height: f32, ink: Hsla) -> Div {
    let art = recent_art_height(m, height);
    let side = art.min(width);
    column()
        .w(px(width))
        .h(px(height))
        .items_center()
        .gap_0()
        .child(
            div()
                .flex_none()
                .h(px(art))
                .w(px(side))
                .when(m.phone, |el| el.mt(SPACE_MICRO * m.scale))
                .child(effects::empty_island(ink)),
        )
        .child(
            div()
                .flex_none()
                .mt(SPACE_S2 * m.scale)
                .w(METRIC_RECENT_BAR * m.scale)
                .h(SPACE_S1 * m.scale)
                .bg(ink.opacity(0.14))
                .g2(Curve::Control),
        )
}

fn miniature(id: ItemId, world: World, dark: bool, night_mix: f32, scale: f32, shift: f32) -> Div {
    let image = |night| Thumbnail {
        card_shadow: false,
        id: (if night { "night-tile" } else { "day-tile" }, id).into(),
        world,
        night,
        scale,
        shift,
    };
    let previous = if dark { 1. - night_mix } else { night_mix };

    div()
        .absolute()
        .inset_0()
        .child(image(dark))
        .when(previous > 0., |el| {
            el.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(previous)
                    .child(image(!dark)),
            )
        })
}
