use super::*;
use crate::design_system::{ButtonMotion, Continuous, Curve};
use crate::desktop::{model::InstanceIcon, widgets::instance_icon_mark};
use bamboo_ui_home::recent::{Accent, Card, Pose, Rail};
use bamboo_ui_home::thumbnail::{Shelf, Thumbnail};
use bamboo_ui_widgets::action::primary::{Link, LinkIcon};
use gpui_kit::{RenderOnce, ScrollEvent};

pub(super) fn create_width(scale: f32, window: &Window) -> f32 {
    let link = Link::standard(true, scale);
    let mut style = window.text_style();
    style.font_weight = FontWeight::MEDIUM;
    link.width(crate::desktop::staging::line_width(
        tr!("新建"),
        link.size,
        &style,
        window,
    ))
}

/// Everything a tile shows besides the instance itself.
pub(in crate::desktop) struct IslandTile {
    pub id: gpui_kit::ElementId,
    pub label: SharedString,
    pub world: World,
    pub card: Card,
    pub selected: bool,
    /// A check box replaces the badge while several instances are being picked.
    pub checked: Option<(bool, f32)>,
    pub starred: bool,
    /// Work in progress takes the line of the version.
    pub state: Option<(&'static str, StatusTone)>,
    pub more: Option<AnyElement>,
}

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
        let s = m.scale;
        let link = Link::standard(m.phone, s);
        let create = link
            .button(
                "home-new-instance",
                tr!("新建"),
                LinkIcon::Leading(IconName::Plus),
                c,
            )
            .track_focus(&self.home_create_focus)
            .on_click(cx.listener(|view, _, window, cx| view.open_create(window, cx)));
        let all = link
            .button(
                "home-all-instances",
                tr!("查看全部"),
                LinkIcon::Trailing(IconName::ChevronRight),
                c,
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.clear_instance_filters(window, cx);
                view.navigate(Route::Instances, window, cx);
            }));

        row()
            .h(px(m.desktop_tools))
            .flex_none()
            .w_full()
            .gap(SPACE_S1 * s)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(link.size)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("最近游玩")),
            )
            .child(divider(f32::from(link.size), c.border).ml(SPACE_S2 * s))
            .child(all)
            .child(div().flex_1())
            .child(div().relative().top_0().flex_none().occlude().child(create))
    }

    pub(super) fn home_shelf(
        &mut self,
        m: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ids: Vec<ItemId> = self
            .recent_instances()
            .into_iter()
            .map(|item| item.id)
            .collect();
        let chosen = self.home_current().map(|item| item.id);
        let count = ids.len();
        let mut rail = column().gap_0().w_full();
        let has_instances = !self.library.instances.is_empty();
        if has_instances {
            rail = rail.child(self.recent_header(m, cx));
        } else if m.phone {
            // Keep the empty message below the same scene as the first recent card.
            rail = rail.pt(px(m.desktop_tools));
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
            return self.finish_shelf(rail.child(empty.child(message)), m, cx);
        }

        let layout = Rail::new(m, count);
        let width = m.inner().max(1.);
        let now = Instant::now();
        let changed = self
            .home
            .selection
            .sync(&ids, chosen, now, cx.reduce_motion());
        if self.home.selection.moving() {
            window.request_animation_frame();
        }

        let scroll = self.home.scroll.clone();
        let stride = layout.card.width + layout.gap;
        let grid = (width, stride, count);
        let resized = self.home.grid_size != Some(grid);
        if resized || changed {
            let x = f32::from(scroll.offset().x);
            // Preserve the first visible column across resizes, not its old pixel offset.
            let anchor = match self.home.grid_size.replace(grid) {
                Some((_, previous_stride, _)) if resized => (x / previous_stride).round() * stride,
                Some(_) => x,
                None => 0.,
            };
            let target = ids
                .iter()
                .position(|id| Some(*id) == chosen)
                .map_or(0., |index| layout.reveal(index, width, anchor));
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
                let tile = self.landscape_tile(item, Some(*id) == chosen, card, window, cx);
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
        let compact = self.appearance.compact;
        let scale = if compact {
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
                    compact,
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
                compact,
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
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = item.id;
        let tile = IslandTile {
            id: ("home-instance", id).into(),
            label: item.name.clone().into(),
            world: landscape(item),
            card: card.shelf_icon(),
            selected,
            checked: None,
            starred: false,
            state: None,
            more: (!card.pocket).then(|| self.home_more(item.id, cx)),
        };
        let button = self
            .island_tile(item, tile, window, cx)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.choose_home_tile(id, window, cx);
            }));

        div()
            .w(px(card.width))
            .h(px(card.height))
            .id(("home-tile", id))
            .child(self.home_context(id, button, cx))
    }

    /// An island above its name. The home shelf and the instance library share it.
    pub(in crate::desktop) fn island_tile(
        &self,
        item: &Instance,
        tile: IslandTile,
        window: &Window,
        cx: &App,
    ) -> Button {
        let IslandTile {
            id,
            label,
            world,
            card,
            selected,
            checked,
            starred,
            state,
            more,
        } = tile;
        let mut motion = self.home.selection.pose(item.id);
        if let Some((_, amount)) = checked {
            motion.badge *= 1. - amount;
        }
        let scene = self.island_thumbnail(item, world, card, cx);
        let caption = icon_caption(item, card, starred, state, window, cx);
        let slots = card.corners();
        let slot = move |x| {
            row()
                .absolute()
                .left(px(x))
                .top(px(slots.top))
                .size(px(slots.side))
                .justify_center()
        };
        let check = (motion.badge > 0.).then(|| {
            let colors = crate::design_system::palette(cx);
            let badge = Accent::custom(colors.on_accent, colors.accent);
            slot(slots.right).child(selection_check(card, motion, badge, colors.canvas))
        });
        let mark = checked.map(|(checked, amount)| {
            slot(slots.right)
                .opacity(amount)
                .child(crate::design_system::checkbox_mark(
                    ("island-check", item.id),
                    checked,
                ))
        });
        let reduced = cx.reduce_motion();
        let show_actions = cfg!(target_os = "android")
            || window.last_input_was_touch()
            || window.last_input_was_keyboard()
            || window.is_a11y_active();
        let face =
            bamboo_ui_widgets::card::Card::new(px(card.width), px(card.height), px(card.radius));

        face.artwork(
            id,
            label,
            checked.map_or(selected, |(on, _)| on),
            move |body, f| {
                body.child(scene(island_feedback(card, f, reduced)))
                    .child(caption)
                    .children(check)
                    .children(mark)
                    .when_some(more, |el, more| {
                        // The menu blocks the island's hitbox, so it also owns its hover.
                        el.group("island-tile").child(
                            slot(slots.left)
                                .block_mouse_except_scroll()
                                .when(!show_actions, |menu| {
                                    menu.opacity(0.)
                                        .group_hover("island-tile", |style| style.opacity(1.))
                                        .hover(|style| style.opacity(1.))
                                })
                                .child(more),
                        )
                    })
            },
        )
    }

    fn island_thumbnail(
        &self,
        item: &Instance,
        world: World,
        card: Card,
        cx: &App,
    ) -> impl FnOnce(f32) -> Div + use<> {
        let id = item.id;
        let dark = night(cx);
        let style = if card.pocket {
            Shelf::Landscape
        } else {
            Shelf::Regular
        };
        let amount = self.home.lighting.frame.thumbnail;
        move |shift| {
            div()
                .absolute()
                .left(px(card.art_x))
                .top(px(card.art_y))
                .w(px(card.art_width))
                .h(px(card.art_height))
                .child(miniature(id, world, dark, amount, style, shift))
        }
    }
}

impl Home {
    /// Follow the library page with the same check animation as the shelf.
    pub(in crate::desktop) fn sync_island_selection(
        &mut self,
        ids: &[ItemId],
        chosen: Option<ItemId>,
        window: &Window,
        cx: &App,
    ) {
        let selection = &mut self.selection;
        selection.sync(
            ids,
            chosen,
            Instant::now(),
            chosen.is_none() || cx.reduce_motion(),
        );
        if selection.moving() {
            window.request_animation_frame();
        }
    }
}

/// Keep the badge mounted while its fill reverses. The label uses only the visible width.
#[derive(IntoElement)]
struct FavoriteBadge {
    id: ItemId,
    active: bool,
    scale: f32,
}

impl RenderOnce for FavoriteBadge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = crate::design_system::selection_amount(
            ("island-favorite", self.id).into(),
            self.active,
            window,
            cx,
        );
        let side = ICON_COMPACT * self.scale;
        if !self.active && amount <= 0. {
            return div().flex_none();
        }
        let mark = bamboo_ui_widgets::action::favorite_icon(self.active);
        row()
            .flex_none()
            .justify_end()
            .w((side + SPACE_S1 * self.scale) * amount)
            .h(side)
            .opacity(amount)
            .child(crate::design_system::action_glyph(
                mark,
                side,
                ButtonMotion::default(),
            ))
            .text_color(crate::design_system::palette(cx).accent_ink)
    }
}

fn icon_caption(
    item: &Instance,
    icon: Card,
    starred: bool,
    state: Option<(&'static str, StatusTone)>,
    window: &Window,
    cx: &App,
) -> Div {
    let colors = crate::design_system::palette(cx);
    let scale = icon.scale;
    let (title, line, gap) = if icon.pocket {
        (TEXT_LABEL, TEXT_CAPTION.line_height, SPACE_MICRO)
    } else {
        (TEXT_CARD_TITLE, TEXT_LABEL.line_height, SPACE_S2)
    };
    let mut style = window.text_style();
    style.font_weight = FontWeight::SEMIBOLD;
    let right = if icon.inline { icon.art_x } else { 0. };
    let badge = if starred {
        ICON_COMPACT + SPACE_S1
    } else {
        SPACE_S0
    };
    let width = icon.width - icon.caption_left() - right - f32::from(badge) * scale;
    let double_line = line * 2. + TEXT_CAPTION.line_height;
    let wrap = (!icon.pocket || icon.inline && icon.height >= f32::from(double_line) * scale)
        && crate::desktop::staging::line_width(&item.name, title.size * scale, &style, window)
            .ceil()
            > width;
    let name = div()
        .min_w_0()
        .when(!icon.inline, |el| el.text_center())
        .when_else(
            wrap,
            |el| el.whitespace_normal().line_clamp(2).text_ellipsis(),
            |el| el.truncate(),
        );
    let heading = title
        .label(name, item.name.clone())
        .text_size(title.size * scale)
        .line_height(line * scale)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.text);
    let heading = row()
        .max_w_full()
        .gap_0()
        .when(!icon.inline, |el| el.justify_center())
        .child(heading)
        .child(FavoriteBadge {
            id: item.id,
            active: starred,
            scale,
        });
    let (note, ink) = match state {
        Some((label, tone)) => (label.to_owned(), tone.color(colors)),
        None => (
            format!("{} · {}", item.version, item.loader.label()),
            colors.text_muted,
        ),
    };
    let show_icon = !icon.pocket && !matches!(item.icon, InstanceIcon::Auto);
    let detail = row()
        .max_w_full()
        .gap(SPACE_S1 * scale)
        .when(show_icon, |line| {
            line.child(instance_icon_mark(
                item,
                &item.icon,
                ICON_COMPACT * scale,
                cx,
            ))
        })
        .child(
            TEXT_CAPTION
                .label(div().min_w_0().truncate(), note)
                .text_size(TEXT_CAPTION.size * scale)
                .line_height(TEXT_CAPTION.line_height * scale)
                .text_color(ink),
        );
    column()
        .absolute()
        .left(px(icon.caption_left()))
        .right(px(right))
        .when_else(
            icon.inline,
            |el| el.top_0().bottom_0().justify_center().items_start(),
            |el| {
                el.top(px(icon.art_y + icon.art_height) + gap * scale)
                    .items_center()
            },
        )
        .gap_0()
        .when(!wrap && (!icon.pocket || icon.inline), |el| {
            el.gap(SPACE_MICRO * scale)
        })
        .child(heading)
        .child(detail)
}

/// The check alone marks the current island. Its rim matches the page behind it.
fn selection_check(card: Card, pose: Pose, accent: Accent, rim_color: Hsla) -> Div {
    let factor = pose.badge * card.scale;
    let side = card.badge_size * pose.badge;
    let rim = logical::STROKE_FOCUS * factor;
    let glyph = if card.pocket {
        logical::ICON_TINY
    } else {
        logical::METRIC_RECENT_BADGE_GLYPH
    };

    row()
        .flex_none()
        .size(px(side + rim * 2.))
        .rounded_full()
        .bg(rim_color)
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

/// The button's depth spring preserves quick taps and carries velocity through a re-press.
/// Hover reveals the menu and selection animates the check. Neither moves the island.
fn island_feedback(card: Card, f: ButtonMotion, reduced: bool) -> f32 {
    if reduced {
        return 0.;
    }

    let travel = (card.art_height * 0.04).clamp(
        f32::from(SPACE_MICRO) * card.scale,
        f32::from(SPACE_S1) * card.scale,
    );
    travel * f.depth.clamp(0., 1.)
}

fn miniature(
    id: ItemId,
    world: World,
    dark: bool,
    night_mix: f32,
    shelf: Shelf,
    shift: f32,
) -> Div {
    let image = |night| {
        Thumbnail {
            card_shadow: false,
            id: (if night { "night-tile" } else { "day-tile" }, id).into(),
            world,
            night,
            scale: 1.,
            shift: 0.,
        }
        .on_shelf(shelf, shift)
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

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn island_travel_stays_visible_in_compact_cells_and_bounded_in_large_cells() {
        for (side, scale) in [(86., 0.875), (184., 1.), (250., 1.25)] {
            let card = Card::gallery(side, side + 48., scale, side < 100.);
            let mut input = ButtonMotion::default();
            input.depth = 1.;
            let down = island_feedback(card, input, false);
            assert!(down >= f32::from(SPACE_MICRO) * scale);
            assert!(down <= f32::from(SPACE_S1) * scale);
            assert_eq!(island_feedback(card, input, true), 0.);

            input.depth = 0.5;
            for density in [1., 1.25, 2., 3.] {
                let moved = (island_feedback(card, input, false) * density).round();
                assert!(moved >= 1. && moved <= (down * density).round());
            }
        }
    }

    #[test]
    fn island_uses_one_depth_even_after_mouse_up_or_during_icon_rebound() {
        let card = Card::gallery(86., 108., 1., true);
        let mut input = ButtonMotion::default();
        input.depth = 0.5;
        input.held = true;
        let pressed = island_feedback(card, input, false);
        assert!(pressed > 0.);

        input.held = false;
        input.hover = 1.;
        input.icon_hover = 1.;
        input.icon_depth = -0.3;
        assert_eq!(island_feedback(card, input, false), pressed);
        input.touch = true;
        assert_eq!(island_feedback(card, input, false), pressed);
        input.depth = 0.;
        assert_eq!(island_feedback(card, input, false), 0.);
    }
}
