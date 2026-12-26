#[cfg(target_os = "android")]
mod table;
#[cfg(target_os = "android")]
pub(super) use table::Tablet;

use super::*;
use crate::design_system::{Continuous, Curve};
use bamboo_ui_home::recent::{Accent, Card, Face, Pose, Rail};
use bamboo_ui_home::thumbnail::{Shelf, Thumbnail};
use gpui_kit::ScrollEvent;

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

    fn recent_header(&self, m: Layout, cx: &Context<Self>) -> Div {
        let c = self.home.lighting.frame.colors;
        let s = m.shelf_scale;
        let link = |id: &'static str, label: &'static str, add: bool| {
            let height = px(m.desktop_tools).min(BUTTON_MEDIUM * s);
            Button::animated(id, label, crate::design_system::ICON_HOVER_MS, move |f| {
                let text = if m.pocket { TEXT_LABEL } else { TEXT_ACTION };
                let glyph = if add {
                    IconName::Plus
                } else {
                    IconName::ChevronRight
                };
                let side = if add && !m.pocket {
                    TEXT_CARD_TITLE.size
                } else {
                    ICON_COMPACT
                };
                let icon = crate::design_system::action_glyph(glyph, side * s, f);
                let content = row()
                    .relative()
                    .top(px(f.icon_depth))
                    .gap(SPACE_S1 * s)
                    .text_size(text.size * s)
                    .line_height(text.line_height * s)
                    .when(!add, |row| row.child(label))
                    .child(icon);

                tool_surface(c, f, false)
                    .h(height)
                    .min_w(CONTROL_ANDROID_MIN_TARGET_DP * s)
                    .px(SPACE_S2 * s)
                    .child(content.when(add, |row| row.child(label)))
            })
            .layout_scale(f32::from(height) / f32::from(BUTTON_MEDIUM))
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
        let title = if m.pocket { TEXT_BODY } else { TEXT_H2 };

        row()
            .h(px(m.desktop_tools))
            .flex_none()
            .w_full()
            .gap(SPACE_S1 * s)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(title.size * s)
                    .line_height(title.line_height * s)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("最近游玩")),
            )
            .child(create)
            .child(divider(logical::ICON_COMPACT * s, c.text.opacity(0.18)))
            .child(all)
    }

    pub(super) fn home_shelf(
        &mut self,
        m: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ids: Vec<ItemId> = self.matched(cx).into_iter().map(|item| item.id).collect();
        let chosen = self.home_current().map(|item| item.id);
        let count = ids.len();
        let mut rail = column().gap_0().w_full();
        #[cfg(target_os = "android")]
        if !m.pocket
            && let Some(tablet) = self.home.tablet.as_deref()
        {
            rail = rail.child(tablet.header(self, m, count, window, cx));
            if tablet.show_list(m) && count > 0 {
                let selected = ids.iter().position(|id| Some(*id) == chosen);
                let table = row()
                    .h(px(m.shelf))
                    .gap_0()
                    .w_full()
                    .flex_none()
                    .child(tablet.rows(self, ids, selected, m, window, cx));
                return self.finish_shelf(rail.child(table), m, cx);
            }
        }
        let has_instances = !self.library.instances.is_empty();
        if has_instances && (m.pocket || !cfg!(target_os = "android")) {
            rail = rail.child(self.recent_header(m, cx));
        }

        if count == 0 {
            self.home.selection = Default::default();
            self.home.grid_size = None;
            self.home.pan = None;
            let message = if has_instances {
                tr!("尚无游玩记录")
            } else {
                tr!("还没有实例。可以新建实例或下载整合包。")
            };
            let empty = row()
                .w_full()
                .h(px(m.shelf))
                .justify_center()
                .text_color(self.home.lighting.frame.colors.text_muted);
            #[cfg(target_os = "android")]
            let empty = self.empty_recent(empty, message, cx);
            #[cfg(not(target_os = "android"))]
            let empty = empty.child(message);
            return self.finish_shelf(rail.child(empty), m, cx);
        }

        let layout = Rail::new(m, count);
        let width = m.inner();
        let now = Instant::now();
        let changed = self
            .home
            .selection
            .sync(&ids, chosen, now, cx.reduce_motion());
        if self.home.selection.moving() {
            window.request_animation_frame();
        }

        let scroll = self.home.scroll.clone();
        let grid = (width, layout.card.width, count);
        let resized = self.home.grid_size != Some(grid);
        if resized || changed {
            self.home.grid_size = Some(grid);
            let x = f32::from(scroll.offset().x);
            let target = ids
                .iter()
                .position(|id| Some(*id) == chosen)
                .map_or(0., |index| layout.reveal(index, width, x));
            if resized || cx.reduce_motion() || x == target {
                self.home.pan = None;
                scroll.set_offset(point(px(target), px(0.)));
            } else {
                self.home.pan = Some(Spring::rest(x, now).aim(target, now, MOTION_NORMAL));
            }
        }

        if let Some(pan) = self.home.pan {
            let x = if pan.moving(now) && !cx.reduce_motion() {
                window.request_animation_frame();
                pan.position(now)
            } else {
                self.home.pan = None;
                pan.target()
            };
            scroll.set_offset(point(px(x), px(0.)));
        }

        let mut items = row()
            .h(px(m.shelf))
            .w(px(layout.width))
            .gap_0()
            .flex_none()
            .items_start();
        for (index, id) in ids.iter().enumerate() {
            if let Some(item) = self.library.instance(*id) {
                let start = progress(
                    Some(self.home.shelf),
                    (index as f32 * 44.).min(170.),
                    420.,
                    window,
                    cx,
                );
                let (card, step) = layout.slot(index);
                let width = if index + 1 == count { card.width } else { step };
                let tile = self.landscape_tile(item, Some(*id) == chosen, card, cx);
                items = items.child(lift(start).flex_none().w(px(width)).child(tile));
            }
        }

        let content = div()
            .id("home-shelf")
            .w(px(width))
            .flex_none()
            .h(px(m.shelf))
            .when(layout.width > width + 0.5, |el| {
                el.track_scroll(&scroll)
                    .overflow_x_scroll()
                    .on_scroll(cx.listener(move |view, e: &ScrollEvent, _, cx| {
                        view.home.pan = None;
                        if e.source == gpui_kit::ScrollSource::Pointer {
                            let delta = e.delta.pixel_delta(px(layout.card.width / 3.));
                            if delta.x.abs() < delta.y.abs() {
                                let x = (scroll.offset().x + delta.y)
                                    .clamp(px(width - layout.width), px(0.));
                                scroll.set_offset(point(x, px(0.)));
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }
                    }))
            })
            .child(items);

        self.finish_shelf(rail.child(content), m, cx)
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

    fn landscape_tile(
        &self,
        item: &Instance,
        selected: bool,
        card: Card,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = item.id;
        let world = landscape(item);
        let dark = night(cx);
        let amount = self.home.lighting.frame.thumbnail;
        let motion = self.home.selection.pose(id);
        let palette = crate::design_system::palette(cx);
        let stock = Appearance::current(cx).default_palette();
        let accent = if palette.accent == stock.accent && palette.on_accent == stock.on_accent {
            Accent::new(dark, card.pocket)
        } else {
            Accent::custom(palette.accent, palette.on_accent)
        };
        let face = Face {
            id: ("recent-face", id).into(),
            card,
            scene: world.into(),
            night: dark,
            accent,
            title: item.name.clone().into(),
            detail: format!("{} · {}", item.version, item.loader.label()).into(),
            ink: motion.ink,
        };
        let side = if card.pocket {
            ICON_MEDIUM
        } else {
            METRIC_AVATAR_SMALL
        };
        let badge = crate::desktop::instance_icons::landscape_badge(item, side * card.scale, cx);
        let style = if card.pocket {
            Shelf::Landscape
        } else {
            Shelf::Regular
        };
        let more = (!card.pocket).then(|| self.home_more(item, cx));
        let button = Button::animated(
            ("home-instance", id),
            item.name.clone(),
            crate::design_system::ICON_HOVER_MS,
            move |f| {
                let art = div()
                    .absolute()
                    .left(px(card.art_x))
                    .top(px(card.art_y + motion.shift(card.art_height)))
                    .w(px(card.art_width))
                    .h(px(card.art_height))
                    .child(miniature(id, world, dark, amount, Some(style), 0.))
                    .children(badge);
                div()
                    .relative()
                    .w(px(card.width))
                    .h(px(card.height))
                    .child(face)
                    .child(art)
                    .when(motion.badge > 0., |el| {
                        el.child(selection_check(card, motion, accent))
                    })
                    .when_some(more, |el, more| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(card.badge_y))
                                .right(SPACE_S3 * card.scale)
                                .opacity((f.hover * 1.4).min(1.))
                                .child(more),
                        )
                    })
            },
        )
        .full_width()
        .focus_inside_from(Curve::Uniform(px(card.radius)), px(card.reveal))
        .selected_in_content(selected)
        .on_click(cx.listener(move |view, _, window, cx| {
            view.choose_home_tile(id, window, cx);
        }));

        div()
            .w(px(card.width))
            .h(px(card.height))
            .id(("home-tile", id))
            .child(self.home_context(id, button, cx))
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

fn selection_check(card: Card, pose: Pose, accent: Accent) -> Div {
    let factor = pose.badge * card.scale;
    let side = card.badge_size * pose.badge;
    let rim = logical::STROKE_FOCUS * factor;
    let offset = (card.badge_size - side) * 0.5 - rim;
    let glyph = if card.pocket {
        logical::ICON_TINY
    } else {
        logical::METRIC_RECENT_BADGE_GLYPH
    };

    row()
        .absolute()
        .left(px(card.badge_x + offset))
        .top(px(card.badge_y + offset))
        .size(px(side + rim * 2.))
        .rounded_full()
        .bg(accent.fill())
        .justify_center()
        .child(
            row()
                .flex_none()
                .size(px(side))
                .rounded_full()
                .bg(accent.ink())
                .text_color(accent.fill())
                .justify_center()
                .child(effects::check(glyph * factor, pose.stroke)),
        )
}

fn miniature(
    id: ItemId,
    world: World,
    dark: bool,
    night_mix: f32,
    shelf: Option<Shelf>,
    shift: f32,
) -> Div {
    let image = |night| {
        let thumb = Thumbnail {
            card_shadow: false,
            id: (if night { "night-tile" } else { "day-tile" }, id).into(),
            world,
            night,
            scale: 1.,
            shift,
        };
        match shelf {
            Some(style) => thumb.on_shelf(style).into_any_element(),
            None => thumb.into_any_element(),
        }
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
