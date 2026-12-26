use super::*;
use crate::design_system::{Continuous, Curve, ICON_HOVER_MS, action_glyph};
use crate::desktop::home::{effects::glyph, landscape, night, palette};
use bamboo_ui_home::thumbnail::Thumbnail;
use bamboo_ui_instances::rows::CardCounts;
pub(super) use bamboo_ui_instances::rows::Shelf;
use gpui_kit::{AnyElement, ClickEvent, FontWeight, Hsla, MouseButton, WeakEntity, rgb};

#[cfg(target_os = "android")]
use super::touch::{Card, fit_title};

fn card_title() -> Div {
    TEXT_CARD_TITLE.apply(div())
}

fn card_metadata(line: Div) -> Div {
    line.text_size(ui_length(TEXT_COMPACT.size))
        .line_height(ui_length(TEXT_COMPACT.line_height))
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Mods,
    Saves,
    Updates,
}

/// Clip the two families of parallel lines to the same elliptical footprint as the still.
#[cfg(target_os = "android")]
pub(super) fn grid_floor(dark: bool) -> impl IntoElement {
    use gpui_kit::{PathBuilder, canvas, point};

    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center() + point(px(0.), bounds.size.height * 0.15);
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let grid = Hsla::from(rgb(if dark { 0x5c827e } else { 0x96aba3 }));
            for (radius, opacity) in [(1., 0.08), (0.76, 0.09), (0.53, 0.1)] {
                let mut path = PathBuilder::stroke(px(0.65));
                let rx = width * 0.498 * radius;
                let ry = height * 0.35 * radius;
                for (degrees, spacing) in [(20.3_f32, 23.), (-33.7, 28.)] {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    let range = (rx * sin).hypot(ry * cos).max(1.);
                    let count = (range / spacing).floor() as i32;
                    let normal = point(-rx * sin / range, ry * cos / range);
                    for index in -count..=count {
                        let dy = index as f32 * spacing / range;
                        let dx = (1. - dy * dy).max(0.).sqrt();
                        let at = |x: f32| {
                            center
                                + point(
                                    px(rx * (normal.x * dy + normal.y * x)),
                                    px(ry * (normal.y * dy - normal.x * x)),
                                )
                        };

                        path.move_to(at(-dx));
                        path.line_to(at(dx));
                    }
                }

                if let Ok(lines) = path.build() {
                    window.paint_path(lines, grid.opacity(opacity));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

impl AppShell {
    // Each list item is a whole row. Keep just the library indices and identities
    // for offscreen rows so thumbnail generation stays inside the viewport.
    #[cfg(target_os = "android")]
    pub(super) fn card_grid(
        &self,
        visible: Vec<(usize, &Instance)>,
        layout: Shelf,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let count = visible.len().div_ceil(layout.columns);
        let slots: Vec<_> = visible.into_iter().map(|(i, item)| (i, item.id)).collect();
        // Include the shadow in the list's clip bounds without moving the card grid.
        let gutter = ui_length(SPACE_S2);
        let rows = gpui_kit::uniform_list("card-rows", count, move |range, window, cx| {
            let Some(shell) = owner.upgrade() else {
                return vec![];
            };
            let view = shell.read(cx);

            range
                .map(|index| {
                    let cards =
                        slots[layout.indices(index, slots.len())]
                            .iter()
                            .filter_map(|&(i, id)| {
                                let item =
                                    view.library.instances.get(i).filter(|item| item.id == id)?;
                                Some(view.instance_card(item, layout, owner.clone(), window, cx))
                            });

                    div().flex().gap(layout.gap).pb(layout.gap).children(cards)
                })
                .collect()
        })
        .px(gutter)
        .pt(layout.top + SPACE_S2 * layout.scale)
        .pb(gutter)
        .flex_1()
        .min_h_0();

        div()
            .id("instance-grid")
            .role(Role::List)
            .aria_label(tr!("实例列表"))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .mx(-gutter)
            .my(-gutter)
            .child(
                crate::design_system::list_scrollbar(rows, &self.instance_list.grid_scroll)
                    .flex_1(),
            )
    }

    /// The card face alone owns the hold. Controls layered above it block its hitbox.
    fn card_trigger(&self, item: &Instance, face: Button, owner: WeakEntity<Self>) -> AnyElement {
        let id = item.id;
        let list = &self.instance_list;
        let multi = list.multi_select;
        let ready = item.directory.is_some();
        let body = face
            .full_width()
            .track_focus(&list.row_focus[&id])
            .when(multi, |button| {
                button
                    .selected_in_content(list.selected.contains(&id))
                    .state(ButtonState::disabled_if(!ready))
            })
            .on_click({
                let owner = owner.clone();

                move |event, window, cx| {
                    if let ClickEvent::Mouse(click) = event
                        && bamboo_ui_widgets::dragged(click.down.position, click.up.position)
                    {
                        return;
                    }

                    let _ = owner.update(cx, |view, cx| {
                        // A hold may have committed before GPUI repainted the card.
                        if view.instance_list.multi_select == multi {
                            view.activate_instance(id, window, cx);
                        }
                    });
                }
            });
        if multi {
            return body.into_any_element();
        }

        #[cfg(not(target_os = "android"))]
        let body = self.instance_actions(item, body, owner.clone(), MouseButton::Right);

        div()
            .relative()
            .w_full()
            .child(body)
            .when(ready, |card| {
                card.child(bamboo_ui_widgets::on_hold(
                    ("select-instance", id),
                    move |_, _, cx| {
                        let _ = owner.update(cx, |view, cx| view.begin_selection(id, cx));
                    },
                ))
            })
            .into_any_element()
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn library_card(
        &self,
        item: &Instance,
        grid: super::library::Grid,
        counts: CardCounts,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let id = item.id;
        let colors = palette(cx);
        let dark = night(cx);
        let list = &self.instance_list;
        let multi = list.multi_select;
        let checked = multi && list.selected.contains(&id);
        let scale = self.appearance.ui_scale();
        let unit = move |value: f32| px(value) * scale;

        // Tighten the art and text columns together between 440 and 360 logical pixels.
        let room = ((f32::from(grid.card) / scale - 360.) / 80.).clamp(0., 1.);
        let middle = f32::from(grid.row) / (2. * scale);
        let tight = grid.card < unit(390.);
        let title_top = middle - 39.;
        let controls = middle + 11.;
        let text_left = CardCounts::text_left(f32::from(grid.card) / scale);
        let art_height = 62. + 12. * room;
        let badge = crate::desktop::instance_icons::landscape_badge(item, unit(24.), cx);

        let entry = list.organizer.entries.get(&id);
        let starred = entry.is_some_and(|entry| entry.tags.favorite);
        let pinned = entry.is_some_and(|entry| entry.tags.pinned);

        let label = if multi {
            tr_format!("选择实例 {}", item.name)
        } else {
            item.name.clone()
        };
        let name = item.name.clone();
        let world = landscape(item);
        let opacity = self.appearance.workspace_surface_opacity();
        let base = if checked {
            colors.surface_selected
        } else {
            colors.surface
        };
        let gold = Hsla::from(rgb(if dark { 0xe8a036 } else { 0xa5671a }));
        let mark = multi.then(|| checkbox_mark(checked, cx));

        // A fresh click target prevents the release of the hold toggling the new check.
        let key = if multi {
            "pick-instance"
        } else {
            "open-instance"
        };
        let body = Button::animated((key, id), label, 220, move |f| {
            // Half of the neutral hover tint matches the library's page background.
            let strength = if checked { 0.5 } else { 1. };
            let over = colors.surface_hover.opacity(f.tint * strength);
            let title = colors.text.blend(colors.accent.opacity(f.hover));
            div()
                .relative()
                .w_full()
                .h(grid.row)
                .rounded(RADIUS_PANEL)
                .bg(base.blend(over).opacity(opacity))
                .g2(Curve::Panel)
                .child(
                    div()
                        .absolute()
                        .left(unit(9. + room))
                        .top(unit(middle - art_height / 2.))
                        .w(unit(if tight { 60. } else { 72. + 16. * room }))
                        .h(unit(art_height))
                        .child(Thumbnail {
                            card_shadow: false,
                            id: ("library-thumbnail", id).into(),
                            world,
                            night: dark,
                            scale: 1.,
                            shift: 0.,
                        })
                        .children(badge),
                )
                .child(
                    card_title()
                        .absolute()
                        .left(unit(text_left))
                        .right(unit(if starred { 52. } else { 16. }))
                        .top(unit(title_top))
                        .truncate()
                        .text_color(title)
                        .child(name),
                )
                .when(starred, |el| {
                    el.child(
                        row()
                            .absolute()
                            .right(unit(14.))
                            .top(unit(title_top - 7.))
                            .w(unit(36.))
                            .h(unit(36.))
                            .justify_center()
                            .text_color(gold)
                            .child(glyph(IconName::Star, 14., 0., 1.)),
                    )
                })
                .children(mark.map(|mark| {
                    row()
                        .absolute()
                        .right(unit(14.))
                        .top(unit(controls))
                        .w(unit(36.))
                        .h(unit(36.))
                        .justify_center()
                        .child(mark)
                }))
        });

        let mut details = format!("{} · {}", item.version, item.loader.label());
        if pinned {
            details.push_str(" · ");
            details.push_str(tr!("已置顶"));
        }
        let updates = item.available_mod_updates();
        let state = self
            .game_launch
            .status(id)
            .or_else(|| self.instance_install_state(id));
        let tail = if let Some((label, tone)) = state {
            Some(crate::design_system::status(label, tone, cx).into_any_element())
        } else if updates > 0 {
            let face = move |over: f32| {
                row()
                    .h(unit(22.))
                    .gap(unit(3.))
                    .rounded(RADIUS_SM)
                    .whitespace_nowrap()
                    .text_color(colors.accent)
                    .bg(colors.surface_hover.opacity(over))
                    .g2(Curve::Chip)
                    .child("↑")
                    .child(tr!("模组更新"))
            };
            Some(if multi {
                face(0.).into_any_element()
            } else {
                let count = if updates == 1 {
                    tr!("1 项更新").to_owned()
                } else {
                    tr_format!("{} 项更新", updates)
                };
                let owner = owner.clone();
                let button = Button::animated(
                    ("instance-updates", id),
                    format!("{} - {count}", item.name),
                    160,
                    move |f| face(f.tint),
                )
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        view.open_library_section(id, Section::Updates, window, cx)
                    });
                });
                div()
                    .block_mouse_except_scroll()
                    .child(button)
                    .into_any_element()
            })
        } else {
            let played = entry.and_then(|entry| entry.played);
            details.push_str(" · ");
            details.push_str(&Self::library_played(played));
            None
        };

        let stat = |section: Section, label: &'static str, count: usize, icon: IconName| {
            let face = move |f: crate::design_system::ButtonMotion| {
                let over = f.tint;
                let (caption, width) = if section == Section::Saves {
                    (counts.saves_label, counts.saves)
                } else {
                    (label, counts.mods)
                };
                row()
                    .h(unit(30.))
                    .px(unit(3.))
                    .gap(counts.gap)
                    .rounded(RADIUS_CHIP)
                    .whitespace_nowrap()
                    .text_size(counts.font)
                    .line_height(unit(20.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(colors.text_muted.blend(colors.accent.opacity(over)))
                    .bg(colors.surface_hover.opacity(over))
                    .g2(Curve::Chip)
                    .child(action_glyph(icon, unit(16.), f))
                    .child(
                        row()
                            .items_baseline()
                            .gap(unit(4.))
                            .text_color(colors.text)
                            .child(
                                div()
                                    .relative()
                                    .top(-(counts.font * inline_label_lift(caption)))
                                    .w(width)
                                    .truncate()
                                    .child(caption),
                            )
                            .child(
                                div()
                                    .w(counts.number)
                                    .flex_shrink_0()
                                    .text_left()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(CardCounts::display(count)),
                            ),
                    )
            };
            if multi {
                return face(Default::default()).into_any_element();
            }

            let key = if section == Section::Saves {
                "instance-saves"
            } else {
                "instance-mods"
            };
            let owner = owner.clone();
            let button = Button::animated(
                (key, id),
                format!("{} - {label} {count}", item.name),
                ICON_HOVER_MS,
                face,
            )
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    view.open_library_section(id, section, window, cx)
                });
            });

            // Keep the card's detail trigger out of this action's hit test.
            div()
                .block_mouse_except_scroll()
                .child(button)
                .into_any_element()
        };
        let mods = stat(
            Section::Mods,
            tr!("模组"),
            item.mods.len(),
            IconName::Puzzle,
        );
        let saves = stat(
            Section::Saves,
            tr!("游戏存档"),
            item.worlds.len(),
            IconName::Globe,
        );

        div()
            .id(("instance-tile", id))
            .role(Role::ListItem)
            .relative()
            .size_full()
            .child(self.card_trigger(item, body, owner.clone()))
            .child(
                card_metadata(row())
                    .absolute()
                    .left(unit(text_left))
                    .right(unit(16.))
                    .top(unit(middle - 16.))
                    .h(unit(22.))
                    .gap(unit(4.))
                    .text_color(colors.text_muted)
                    .child(div().min_w_0().truncate().child(details))
                    .when(tail.is_some(), |el| {
                        el.child(div().flex_shrink_0().child("·"))
                    })
                    .children(tail.map(|tail| div().flex_shrink_0().child(tail))),
            )
            .child(
                // The extra three pixels leave room for the first button's focus outline.
                row()
                    .absolute()
                    .gap_0()
                    .left(unit(text_left - 6.))
                    .right(unit(if multi { 52. } else { 89. }))
                    .top(unit(controls))
                    .h(unit(36.))
                    .pl(unit(3.))
                    .overflow_hidden()
                    .child(div().flex_shrink_0().child(mods))
                    .child(div().flex_shrink_0().child(saves)),
            )
            .when(!multi, |card| {
                let play = self.library_play(item, scale, owner.clone(), cx);
                card.child(
                    div()
                        .absolute()
                        .right(unit(53.))
                        .top(unit(controls))
                        .block_mouse_except_scroll()
                        .child(play),
                )
                .child(
                    row()
                        .absolute()
                        .right(unit(14.))
                        .top(unit(controls))
                        .w(unit(36.))
                        .h(unit(36.))
                        .justify_center()
                        .child(self.instance_more(item, owner, cx)),
                )
            })
            .into_any_element()
    }

    #[cfg(not(target_os = "android"))]
    fn library_play(
        &self,
        item: &Instance,
        scale: f32,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> Button {
        let id = item.id;
        let colors = palette(cx);
        let enabled = item.content_directory().is_some() && !self.launch_blocked(id);
        let shared = !enabled && self.shared_game_owner(id).is_some();
        // A press on the info icon must not carry over when the owner quits.
        let (key, title, icon) = if shared {
            ("instance-occupied", tr!("共享目录占用"), IconName::Info)
        } else {
            ("instance-play", tr!("启动游戏"), IconName::Play)
        };

        Button::animated((key, id), title, ICON_HOVER_MS, move |f| {
            let rest = if enabled || shared {
                colors.text_muted
            } else {
                colors.text_disabled
            };
            row()
                .w(METRIC_TILE_ART * scale)
                .h(METRIC_TILE_ART * scale)
                .rounded(RADIUS_LG)
                .justify_center()
                .text_color(rest.blend(colors.accent.opacity(f.tint)))
                .bg(colors.surface_hover.opacity(f.tint))
                .g2(Curve::Control)
                .child(if shared {
                    glyph(icon, 17., 0., 1. - f.depth * 0.12)
                } else {
                    action_glyph(icon, ICON_INLINE * scale, f)
                })
        })
        .surface_opacity(0.)
        .state(ButtonState::disabled_if(!enabled && !shared))
        .on_click(move |_, window, cx| {
            let _ = owner.update(cx, |view, cx| {
                if shared {
                    view.explain_shared_game(id, cx);
                } else {
                    view.launch_from(id, Route::Instances, None, window, cx);
                }
            });
        })
    }

    fn open_library_section(
        &mut self,
        id: ItemId,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = if section == Section::Saves {
            DetailTab::Content
        } else {
            DetailTab::Mods
        };
        self.show_detail(id, Route::Instances, tab, window, cx);
        match section {
            Section::Mods => {}
            Section::Saves => self.set_content_kind(ResourceKind::World, None, window, cx),
            Section::Updates => self.show_available_updates(cx),
        }
    }

    /// Recent sessions read as relative time; anything older than last month shows its date.
    fn library_played(played: Option<i64>) -> String {
        use chrono::Datelike as _;

        let Some(date) = played.and_then(chrono::DateTime::from_timestamp_millis) else {
            return tr!("尚未游玩").to_owned();
        };
        let date = date.with_timezone(&chrono::Local);
        let now = chrono::Local::now();
        let days = (now.date_naive() - date.date_naive()).num_days();
        let month = |year: i32, month: u32| year * 12 + month as i32;
        let months = month(now.year(), now.month()) - month(date.year(), date.month());

        match days {
            ..=0 => match (now - date).num_hours() {
                ..=0 => tr!("不到 1 小时前").to_owned(),
                1 => tr!("1 小时前").to_owned(),
                hours => tr_format!("{} 小时前", hours),
            },
            1 => tr!("昨天").to_owned(),
            2..=6 => tr_format!("{} 天前", days),
            7..=13 => tr!("上周").to_owned(),
            _ if months == 1 => tr!("上个月").to_owned(),
            _ => date.format("%Y-%m-%d").to_string(),
        }
    }

    #[cfg(target_os = "android")]
    fn instance_card(
        &self,
        item: &Instance,
        shelf: Shelf,
        owner: WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let id = item.id;
        let colors = palette(cx);
        let dark = night(cx);
        let world = landscape(item);
        let list = &self.instance_list;
        let multi = list.multi_select;
        let checked = multi && list.selected.contains(&id);
        let entry = list.organizer.entries.get(&id);
        let favorite = entry.is_some_and(|e| e.tags.favorite);
        let pinned = entry.is_some_and(|e| e.tags.pinned);
        let played = Self::library_played(entry.and_then(|e| e.played));
        let name = item.name.clone();
        let title = if multi {
            tr_format!("选择实例 {}", item.name)
        } else {
            name.clone()
        };
        let update_count = item.available_mod_updates();
        let status = self
            .game_launch
            .status(id)
            .or_else(|| self.instance_install_state(id));
        let scale = shelf.scale;
        let unit = move |value| px(value) * scale;
        let compact = self.appearance.compact_instances();
        let layout = Card::new(f32::from(shelf.card) / scale, compact);
        let text_left = unit(layout.text_left);
        let stats_left = text_left - unit(Card::ACTION_INSET);
        let track = unit(layout.track);
        let height = unit(Card::HEIGHT);
        let mark = multi.then(|| checkbox_mark(checked, cx));
        let base = if checked {
            colors.surface_selected
        } else {
            colors.surface
        };
        let opacity = self.appearance.workspace_surface_opacity();
        let fill = Hsla::from(rgb(if dark { 0xe8a036 } else { 0xa5671a }));
        let badge = favorite && !multi;
        let title_end = unit(Card::EDGE)
            + if multi || badge {
                (ICON_SMALL + SPACE_TIGHT) * scale
            } else {
                gpui_kit::Pixels::ZERO
            };
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let width = crate::desktop::staging::line_width(
            &name,
            TEXT_CARD_TITLE.size * scale,
            &style,
            window,
        );
        let available = shelf.card - text_left - title_end - STROKE_DIVIDER * 2.;
        let title_size = fit_title(f32::from(TEXT_CARD_TITLE.size), available.into(), width);

        let update = (!multi && status.is_none() && update_count > 0)
            .then(|| tr_format!("{} 项更新", update_count));
        let update_space = update.as_ref().map_or(unit(Card::EDGE), |label| {
            let size = TEXT_CAPTION.size * scale;
            let mut style = window.text_style();
            style.font_weight = FontWeight::MEDIUM;
            let text = crate::desktop::staging::line_width(label, size, &style, window);
            unit(Card::EDGE + 6.) + px(text.ceil())
        });
        // Keep the version and loader intact. The relative time is useful only if it fits.
        let mut metadata = format!("{} · {}", item.version, item.loader.label());
        let space = shelf.card - text_left - update_space;
        let fits = |text: &str| {
            let size = TEXT_COMPACT.size * scale;
            let measured =
                crate::desktop::staging::line_width(text, size, &window.text_style(), window);
            px(measured.ceil()) <= space
        };
        if let Some((label, _)) = status {
            let detail = format!("{metadata} · {label}");
            metadata = if fits(&detail) {
                detail
            } else {
                label.to_owned()
            };
        } else {
            if pinned {
                let value = format!("{metadata} · {}", tr!("已置顶"));
                if fits(&value) {
                    metadata = value;
                }
            }
            if update_count == 0 {
                let value = format!("{metadata} · {played}");
                if fits(&value) {
                    metadata = value;
                }
            }
        }

        // A fresh click target prevents the release of the hold toggling the new check.
        let key = if multi {
            "pick-instance"
        } else {
            "open-instance"
        };
        let body = Button::animated((key, id), title, 220, move |f| {
            let card_fill = base
                .blend(colors.surface_hover.opacity(f.tint))
                .opacity(opacity);
            let face = div().relative().w_full().h(height);

            crate::desktop::staging::subtle_material(face, card_fill, 1., colors)
                .child(
                    div()
                        .absolute()
                        .left(unit(Card::EDGE))
                        .top((height - unit(layout.art)) * 0.5)
                        .size(unit(layout.art))
                        .child(Thumbnail {
                            card_shadow: false,
                            id: ("management-thumbnail", id).into(),
                            world,
                            night: dark,
                            scale: 1.,
                            shift: 0.,
                        }),
                )
                .child(
                    card_title()
                        .absolute()
                        .left(text_left)
                        .right(title_end)
                        .top(unit(Card::TITLE))
                        .text_size(ui_length(px(title_size)))
                        .truncate()
                        .text_color(colors.text)
                        .child(name),
                )
                .child(
                    card_metadata(div())
                        .absolute()
                        .left(text_left)
                        .right(update_space)
                        .top(unit(Card::META))
                        .truncate()
                        .text_color(colors.text_muted)
                        .child(metadata),
                )
                .when(badge, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(unit(Card::TITLE + 5.))
                            .right(unit(Card::EDGE))
                            .text_color(fill)
                            .child(glyph(IconName::Star, 13., 0., 1.)),
                    )
                })
                .children(mark.map(|mark| {
                    div()
                        .absolute()
                        .top(unit(Card::TITLE + 12.) - ICON_SMALL * 0.5)
                        .right(unit(Card::EDGE))
                        .child(mark)
                }))
        })
        .focus_inside(Curve::Panel);
        let card = div()
            .id(("instance-tile", id))
            .role(Role::ListItem)
            .relative()
            .w(shelf.card)
            .flex_shrink_0();

        card.child(self.card_trigger(item, body, owner.clone()))
            .when_some(update, |card, label| {
                let owner = owner.clone();
                let update =
                    Button::animated(("instance-updates", id), label.clone(), 180, move |_| {
                        row()
                            .h(ui_length(BUTTON_SMALL))
                            .text_color(colors.accent)
                            .text_size(ui_length(TEXT_CAPTION.size))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label)
                    })
                    .size(ControlSize::Small)
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            view.open_library_section(id, Section::Updates, window, cx);
                        });
                    });
                card.child(
                    div()
                        .absolute()
                        .top(height - unit(Card::HIT + Card::ACTION_BOTTOM) - BUTTON_SMALL * scale)
                        .right(unit(Card::EDGE))
                        .block_mouse_except_scroll()
                        .child(update),
                )
            })
            .when(!multi, |card| {
                card.child(
                    div()
                        .absolute()
                        .right(unit(Card::ACTION_INSET))
                        .bottom(unit(Card::ACTION_BOTTOM))
                        .child(self.instance_more(item, owner.clone(), cx)),
                )
            })
            .child(
                self.statistics(item, shelf, track, owner, window, cx)
                    .absolute()
                    .left(stats_left)
                    .bottom(unit(Card::ACTION_BOTTOM)),
            )
            .into_any_element()
    }

    fn instance_more(&self, item: &Instance, owner: WeakEntity<Self>, cx: &App) -> AnyElement {
        let c = palette(cx);
        let scale = self.appearance.ui_scale();
        let android = cfg!(target_os = "android");
        #[cfg(target_os = "android")]
        let hit = px(Card::HIT) * scale;
        #[cfg(not(target_os = "android"))]
        let hit = BUTTON_MEDIUM * scale;
        let side = if android { ICON_SMALL } else { ICON_INLINE } * scale;
        let title = if android {
            format!("{} - {}", item.name, tr!("更多操作"))
        } else {
            tr!("更多操作").to_owned()
        };
        let trigger =
            Button::animated(("instance-more", item.id), title, ICON_HOVER_MS, move |f| {
                let fill = c.surface_hover.opacity(f.tint);
                row()
                    .size(hit)
                    .rounded(RADIUS_LG)
                    .justify_center()
                    .when_else(
                        android,
                        |face| {
                            // The target touches the card's corner. Keep its fill inside the curve.
                            face.child(
                                div()
                                    .absolute()
                                    .inset(SPACE_S1 * scale)
                                    .bg(fill)
                                    .g2(Curve::Control),
                            )
                        },
                        |face| face.bg(fill).g2(Curve::Control),
                    )
                    .text_color(c.text_muted.blend(c.accent.opacity(f.tint)))
                    .child(action_glyph(IconName::Ellipsis, side, f))
            });
        div()
            .block_mouse_except_scroll()
            .child(self.instance_actions(item, trigger, owner, MouseButton::Left))
            .into_any_element()
    }

    #[cfg(target_os = "android")]
    fn statistics(
        &self,
        item: &Instance,
        shelf: Shelf,
        track: gpui_kit::Pixels,
        owner: WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> Div {
        let id = item.id;
        let colors = palette(cx);
        let multi = self.instance_list.multi_select;
        let scale = shelf.scale;
        let unit = move |v| px(v) * scale;
        let [mods, saves] = [item.mods.len(), item.worlds.len()].map(CardCounts::display);
        let counts = CardCounts::phone(track, scale, [&mods, &saves], |s, font, weight| {
            let mut style = window.text_style();
            style.font_weight = weight;
            px(crate::desktop::staging::line_width(s, font, &style, window))
        });
        let stat = |section: Section, value: String| {
            let (key, label, count, icon) = if section == Section::Mods {
                (
                    "instance-mods",
                    tr!("模组"),
                    item.mods.len(),
                    IconName::Puzzle,
                )
            } else {
                (
                    "instance-saves",
                    counts.saves_label,
                    item.worlds.len(),
                    IconName::Globe,
                )
            };
            let face = move |f: crate::design_system::ButtonMotion| {
                row()
                    .w(track)
                    .h(unit(Card::HIT))
                    .justify_center()
                    .gap(counts.gap)
                    .rounded(unit(7.))
                    .whitespace_nowrap()
                    .text_size(counts.font)
                    .line_height(unit(20.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(colors.text_muted.blend(colors.accent.opacity(f.tint)))
                    .bg(colors.surface_hover.opacity(f.tint))
                    .g2(Curve::Chip)
                    .child(action_glyph(icon, unit(12.), f))
                    .when(counts.mods > px(0.), |el| {
                        el.child(
                            div()
                                .w(counts.mods)
                                .flex_shrink_0()
                                .text_color(colors.text)
                                .child(label),
                        )
                    })
                    .child(
                        div()
                            .w(counts.number)
                            .flex_shrink_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .child(value),
                    )
            };
            if multi {
                return face(Default::default()).into_any_element();
            }

            let owner = owner.clone();
            let button = Button::animated(
                (key, id),
                format!("{} - {label} {count}", item.name),
                ICON_HOVER_MS,
                face,
            )
            .focus_inside(Curve::Chip)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    view.open_library_section(id, section, window, cx);
                });
            });

            div()
                .block_mouse_except_scroll()
                .child(button)
                .into_any_element()
        };

        row()
            .w(track * 2.)
            .h(unit(Card::HIT))
            .gap_0()
            .child(stat(Section::Mods, mods))
            .child(stat(Section::Saves, saves))
    }
}
