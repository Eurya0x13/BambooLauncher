use super::*;
use crate::design_system::{Continuous, Curve};
use crate::desktop::home::{effects::glyph, landscape, night, palette, shadow};
use bamboo_ui_home::{terrain::World, thumbnail::Thumbnail};
pub(super) use bamboo_ui_instances::rows::{Rows, Shelf};
use gpui_kit::{
    AnyElement, FontWeight, Hsla, MouseButton, WeakEntity, linear_color_stop, linear_gradient, rgb,
};

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Mods,
    Saves,
    Updates,
}

/// Clip the two families of parallel lines to the same elliptical footprint as the still.
fn grid_floor(dark: bool) -> impl IntoElement {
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
    pub(super) fn card_grid(
        &self,
        visible: Vec<(usize, &Instance)>,
        layout: Shelf,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let count = visible.len().div_ceil(layout.columns);
        let slots: Vec<_> = visible.into_iter().map(|(i, item)| (i, item.id)).collect();
        let gutter = ui_length(layout.padding);
        let rows = gpui_kit::uniform_list("card-rows", count, move |range, _, cx| {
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
                                Some(view.instance_card(item, layout, owner.clone(), cx))
                            });

                    div().flex().gap(layout.gap).pb(layout.gap).children(cards)
                })
                .collect()
        })
        .px(gutter)
        .pt(layout.top)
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
            .child(
                crate::design_system::list_scrollbar(rows, &self.instance_list.grid_scroll)
                    .flex_1(),
            )
    }

    fn instance_card(
        &self,
        item: &Instance,
        shelf: Shelf,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let id = item.id;
        let colors = palette(cx);
        let dark = night(cx);
        let world = landscape(item);
        let biome = match world {
            World::Island { biome, .. } => usize::from(biome),
            _ => world.index(),
        };
        let (scale, offset) = match world {
            World::Island { .. } => (0.96, 0.01),
            _ if shelf.short => (0.91, 0.025),
            _ => (0.87, 0.025),
        };
        let washes = [0xb8e5cf, 0xb9d6fa, 0xffcd91, 0xfbc7db, 0xf1ce94, 0xa6b5d7];
        let wash = Hsla::from(rgb(washes[biome % washes.len()]));
        let list = &self.instance_list;
        let multi = list.multi_select;
        let checked = multi && list.selected.contains(&id);
        let base = if checked {
            colors.surface_selected
        } else {
            colors.surface
        };
        let opacity = self.appearance.workspace_surface_opacity();
        let tint = |strength| base.blend(wash.opacity(strength)).opacity(opacity);
        let top = tint(if dark { 0.16 } else { 0.44 });
        let bottom = tint(if dark { 0.06 } else { 0.16 });
        let label = if multi {
            tr_format!("选择实例 {}", item.name)
        } else {
            item.name.clone()
        };

        let inset = shelf.inset;
        let main = px(if shelf.short { 54. } else { 66. }) * shelf.scale;
        let footer = px(if shelf.short { 44. } else { 48. }) * shelf.scale;
        let identity = self.identity(item, shelf, false, cx);
        let action_width = px(if shelf.short { 54. } else { 66. }) * shelf.scale;
        let mark = multi.then(|| checkbox_mark(checked, cx));
        let body = Button::animated(("open-instance", id), label, 220, move |f| {
            let active = if checked {
                1.
            } else {
                f.hover * 0.46 + f.tint * 0.4
            };
            let border = colors.border.blend(colors.accent.opacity(active.min(1.)));
            column()
                .relative()
                .w_full()
                .gap_0()
                .rounded(px(18.))
                .border(STROKE_DIVIDER)
                .border_color(border)
                .shadow(vec![shadow(
                    colors.shadow.opacity(0.05 + f.hover * 0.06),
                    4.,
                    12.,
                    -5.,
                )])
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(top, 0.16),
                    linear_color_stop(bottom, 1.),
                ))
                .g2(Curve::Panel)
                .child(
                    div()
                        .relative()
                        .h(shelf.scene)
                        .w_full()
                        .child(grid_floor(dark))
                        .child(Thumbnail {
                            card_shadow: true,
                            id: ("management-thumbnail", id).into(),
                            world,
                            night: dark,
                            scale,
                            shift: f32::from(shelf.scene) * offset,
                        }),
                )
                .child(
                    row()
                        .px(inset)
                        .h(main)
                        .pb(SPACE_S1)
                        .text_color(colors.text.blend(colors.accent.opacity(if checked {
                            1.
                        } else {
                            f.hover
                        })))
                        .child(identity)
                        .when(!multi, |r| r.child(div().w(action_width).flex_shrink_0())),
                )
                .child(
                    div()
                        .mx(inset)
                        .h(footer)
                        .border_t(STROKE_DIVIDER)
                        .border_color(colors.border),
                )
                .children(mark.map(|mark| div().absolute().top(px(15.)).right(px(15.)).child(mark)))
        })
        .full_width()
        .track_focus(&list.row_focus[&id])
        .when(multi, |button| {
            button
                .selected_in_content(checked)
                .state(ButtonState::disabled_if(item.directory.is_none()))
        })
        .on_click({
            let owner = owner.clone();
            move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| view.activate_instance(id, window, cx));
            }
        });
        let card = div()
            .id(("instance-tile", id))
            .role(Role::ListItem)
            .relative()
            .w(shelf.card)
            .flex_shrink_0();

        card.child(if multi {
            body.into_any_element()
        } else {
            self.instance_menu(item, body, owner.clone())
        })
        .when(!multi, |card| {
            let enabled = item.content_directory().is_some() && !self.launch_blocked(id);
            let shared = !enabled && self.shared_game_owner(id).is_some();
            let (label, title, icon) = if shared {
                (tr!("占用"), tr!("共享目录占用"), IconName::Info)
            } else {
                (tr!("启动"), tr!("启动游戏"), IconName::Play)
            };

            // A press on the info icon must not carry over when the owner quits.
            let key = if shared {
                "instance-occupied"
            } else {
                "instance-play"
            };
            let play = Button::animated((key, id), title, 180, move |f| {
                row()
                    .w(action_width)
                    .h(px(42.) * shelf.scale)
                    .gap(SPACE_S1)
                    .rounded(px(10.))
                    .justify_center()
                    .text_color(if enabled {
                        colors.accent
                    } else if shared {
                        colors.text_muted
                    } else {
                        colors.text_disabled
                    })
                    .bg(colors.surface_selected.opacity(f.tint))
                    .g2(Curve::Control)
                    .text_size(ui_length(px(if shelf.short { 13. } else { 14. })))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(glyph(icon, 14., 0., 1. - f.depth * 0.12))
                    .child(label)
            })
            .surface_opacity(0.)
            .state(ButtonState::disabled_if(!enabled && !shared))
            .on_click({
                let owner = owner.clone();
                move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if shared {
                            view.explain_shared_game(id, cx);
                        } else {
                            view.launch_from(id, Route::Instances, None, window, cx);
                        }
                    });
                }
            });

            let pad = if shelf.short { px(1.) } else { px(7.) };
            card.child(
                div()
                    .absolute()
                    .right(pad)
                    .top(pad)
                    .child(self.instance_more(item, owner.clone(), cx)),
            )
            .child(
                row()
                    .absolute()
                    .bottom(footer + STROKE_DIVIDER)
                    .h(main)
                    .pb(SPACE_S1)
                    .right(inset - SPACE_S2)
                    .child(div().block_mouse_except_scroll().child(play)),
            )
        })
        .child(
            row()
                .absolute()
                .bottom(STROKE_DIVIDER)
                .left(inset - SPACE_S1)
                .right(inset)
                .h(footer)
                .child(self.statistics(item, shelf, false, owner, cx)),
        )
        .into_any_element()
    }

    fn identity(&self, item: &Instance, shelf: Shelf, list: bool, cx: &App) -> Div {
        let colors = palette(cx);
        let title = if shelf.short || list {
            16.
        } else {
            (f32::from(shelf.card) * 0.058 / shelf.scale).clamp(17., 21.)
        };
        let spacing = if shelf.short { px(6.) } else { px(9.) };
        let flags = self
            .instance_list
            .organizer
            .markers(item.id)
            .filter(|(_, glyph)| *glyph != IconName::Folder)
            .map(|(_, icon)| {
                div()
                    .text_color(if icon == IconName::Star {
                        rgb(0xe8a036).into()
                    } else {
                        colors.text_muted
                    })
                    .child(glyph(icon, 13., 0., 1.))
            });

        column()
            .flex_1()
            .gap(if shelf.short { px(3.) } else { px(5.) })
            .child(
                div()
                    .truncate()
                    .text_size(ui_length(px(title)))
                    .line_height(ui_length(px(title * 1.3)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(item.name.clone()),
            )
            .child(
                row()
                    .gap(spacing)
                    .text_color(colors.text_muted)
                    .text_size(ui_length(px(if shelf.short { 12. } else { 14. })))
                    .line_height(ui_length(px(if shelf.short { 17. } else { 20. })))
                    .child(div().truncate().child(item.version.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(1.))
                            .h(px(12.))
                            .bg(colors.border_control),
                    )
                    .child(div().truncate().child(item.loader.label()))
                    .children(flags),
            )
    }

    fn instance_more(&self, item: &Instance, owner: WeakEntity<Self>, cx: &App) -> AnyElement {
        let c = palette(cx);
        let trigger = Button::animated(
            ("instance-more", item.id),
            tr!("更多操作"),
            180,
            move |f| {
                row()
                    .size(px(if cfg!(target_os = "android") {
                        44.
                    } else {
                        36.
                    }))
                    .rounded(px(10.))
                    .justify_center()
                    .bg(c.surface_hover.opacity(f.tint))
                    .g2(Curve::Control)
                    .text_color(c.text_muted)
                    .child(glyph(IconName::Ellipsis, 17., 0., 1.))
            },
        );
        div()
            .block_mouse_except_scroll()
            .child(self.instance_actions(item, trigger, owner, MouseButton::Left))
            .into_any_element()
    }

    fn statistics(
        &self,
        item: &Instance,
        shelf: Shelf,
        list: bool,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> Div {
        let id = item.id;
        let updates = item.available_mod_updates();
        let colors = palette(cx);
        let multi = self.instance_list.multi_select;
        let compact = !list && shelf.card < px(292.) * shelf.scale;
        let small = shelf.short || compact;
        let status = self
            .game_launch
            .status(id)
            .or_else(|| self.instance_install_state(id));
        let tight =
            compact && shelf.card < px(260.) * shelf.scale && (status.is_some() || updates > 0);
        let stat = |section: Section, label: String, icon: IconName| {
            let update = section == Section::Updates;
            let face = move |over: f32| {
                row()
                    .gap(if small { SPACE_S1 } else { px(6.) })
                    .h(ui_length(px(if update { 28. } else { 38. })))
                    .px(if small { px(3.) } else { px(6.) })
                    .rounded(px(7.))
                    .whitespace_nowrap()
                    .text_size(ui_length(px(if small { 12. } else { 13. })))
                    .text_color(if update {
                        colors.accent
                    } else {
                        colors.text_muted.blend(colors.accent.opacity(over))
                    })
                    .bg(colors
                        .surface_selected
                        .opacity(if update { 1. } else { over }))
                    .g2(Curve::Chip)
                    .when(if update { !compact } else { !tight }, |r| {
                        r.child(glyph(icon, if small { 13. } else { 15. }, 0., 1.))
                    })
                    .child(label)
            };
            if multi {
                return face(0.).into_any_element();
            }

            let owner = owner.clone();
            let (key, label) = match section {
                Section::Mods => ("instance-mods", tr!("模组")),
                Section::Saves => ("instance-saves", tr!("存档")),
                Section::Updates => ("instance-updates", tr!("可更新")),
            };
            let button = Button::animated(
                (key, id),
                format!("{} - {label}", item.name),
                160,
                move |f| face(f.tint),
            )
            .layout_scale(0.85)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    let tab = if section == Section::Saves {
                        DetailTab::Content
                    } else {
                        DetailTab::Mods
                    };
                    view.show_detail(id, Route::Instances, tab, window, cx);
                    match section {
                        Section::Mods => {}
                        Section::Saves => {
                            view.set_content_kind(ResourceKind::World, None, window, cx)
                        }
                        Section::Updates => view.show_available_updates(cx),
                    }
                });
            });

            // Keep the card's detail trigger out of this action's hit test.
            div()
                .block_mouse_except_scroll()
                .child(button)
                .into_any_element()
        };
        let suffix = status
            .map(|(label, tone)| crate::design_system::status(label, tone, cx).into_any_element())
            .or_else(|| {
                (updates > 0).then(|| {
                    stat(
                        Section::Updates,
                        if updates == 1 {
                            tr!("1 项更新").to_owned()
                        } else {
                            tr_format!("{} 项更新", updates)
                        },
                        IconName::RefreshCw,
                    )
                })
            });

        row()
            .w_full()
            .gap(px(2.))
            .overflow_hidden()
            .child(stat(
                Section::Mods,
                if item.mods.len() == 1 {
                    tr!("1 模组").to_owned()
                } else {
                    format!("{} {}", item.mods.len(), tr!("模组"))
                },
                IconName::Puzzle,
            ))
            .child(stat(
                Section::Saves,
                if item.worlds.len() == 1 {
                    tr!("1 存档").to_owned()
                } else {
                    tr_format!("{} 存档", item.worlds.len())
                },
                IconName::Globe,
            ))
            .child(div().flex_1())
            .children(suffix)
    }

    pub(super) fn instance_row(
        &self,
        item: &Instance,
        shelf: Shelf,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let id = item.id;
        let list = &self.instance_list;
        let multi = list.multi_select;
        let checked = multi && list.selected.contains(&id);
        let colors = palette(cx);
        let height = shelf.row_height();
        let stats = if shelf.narrow {
            px(0.)
        } else {
            px(285.) * shelf.scale
        };
        let last = list
            .organizer
            .entries
            .get(&id)
            .and_then(|entry| entry.played)
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d")
                    .to_string()
            })
            .unwrap_or_else(|| tr!("尚未游玩").into());
        let content = row()
            .w_full()
            .h(height)
            .px(SPACE_S3)
            .gap(SPACE_S4)
            .text_color(colors.text)
            .border_b(STROKE_DIVIDER)
            .border_color(colors.border)
            .when(checked, |row| row.bg(colors.surface_selected))
            .child(instance_mark(item, false, px(40.), cx))
            .child(self.identity(item, shelf, true, cx))
            .when(!shelf.narrow, |row| {
                row.child(TEXT_CAPTION.apply(muted(last, cx)))
            })
            .child(div().w(stats).flex_shrink_0())
            .child(
                div()
                    .w(px(40.))
                    .children(multi.then(|| checkbox_mark(checked, cx))),
            );
        let button = Button::with_content(("open-instance", id), item.name.clone(), content)
            .full_width()
            .tile()
            .variant(ButtonVariant::Ghost)
            .padding(px(0.), px(0.))
            .track_focus(&list.row_focus[&id])
            .when(multi, |button| {
                button
                    .selected_in_content(checked)
                    .state(ButtonState::disabled_if(item.directory.is_none()))
            })
            .on_click({
                let owner = owner.clone();
                move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| view.activate_instance(id, window, cx));
                }
            });
        div()
            .relative()
            .id(("instance-row", id))
            .role(Role::ListItem)
            .child(if multi {
                button.into_any_element()
            } else {
                self.instance_menu(item, button, owner.clone())
            })
            .when(!shelf.narrow, |row| {
                row.child(
                    div()
                        .absolute()
                        .right(px(68.))
                        .top_0()
                        .h(height)
                        .flex()
                        .items_center()
                        .w(stats)
                        .child(self.statistics(item, shelf, true, owner.clone(), cx)),
                )
            })
            .when(!multi, |row| {
                row.child(
                    div()
                        .absolute()
                        .right(SPACE_S2)
                        .top_0()
                        .h(height)
                        .flex()
                        .items_center()
                        .child(self.instance_more(item, owner, cx)),
                )
            })
            .into_any_element()
    }
}
