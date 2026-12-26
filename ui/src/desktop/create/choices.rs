mod wheel;

use super::*;
use crate::design_system::{Choice, inline_icon, loading_spinner, selection_amount, sized_icon};
use crate::desktop::{
    catalog::loader_icon,
    staging::{fit_title, line_width, units},
    widgets::{menu, picture},
};
use gpui_kit::{Div, Pixels, px};

impl AppShell {
    pub(super) fn create_choices(
        &self,
        wizard: &Wizard,
        height: Pixels,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = f32::from(window.rem_size()) / 16.;
        let available = f32::from(height) / scale;
        // The wheel and loader grid scroll internally. Keep the search field
        // and filters reachable without having to scroll an outer container.
        let room = available.max(142.);
        let title = if wizard.step == Step::Game {
            tr!("从哪个版本开始？")
        } else {
            tr!("想装模组吗？")
        };
        let phone = cfg!(target_os = "android");
        let heading = (room * 0.11).clamp(if phone || room < 220. { 28. } else { 36. }, 56.);
        let page = column().size_full().min_h_0().gap_0().child(
            div()
                .flex_shrink_0()
                .child(fit_title(title, width, heading, window, cx)),
        );

        let page = if wizard.step == Step::Game {
            page.child(self.create_versions(wizard, room - heading, width, cx))
        } else {
            page.child(self.create_loaders(wizard, room - heading, width, window, cx))
        };
        if available >= room {
            return page;
        }

        div().size_full().child(
            div()
                .id("wizard-small-viewport")
                .size_full()
                .overflow_y_scroll()
                .child(page.h(units(room))),
        )
    }

    fn create_versions(&self, wizard: &Wizard, room: f32, width: f32, cx: &Context<Self>) -> Div {
        let picker = self.version_picker(cx);
        let top = if cfg!(target_os = "android") {
            0.
        } else {
            (room * 0.04).min(16.)
        };
        let gap = (room * 0.05).min(24.);
        let height = (room - top - gap - f32::from(BUTTON_MEDIUM)).clamp(64., 396.);
        let page = column().flex_1().min_h_0().gap_0().pt(units(top));
        let directory = match &self.game_versions {
            VersionCatalog::Ready(list) | VersionCatalog::Cached(_, list) => list.clone(),
            VersionCatalog::Failed(error) => {
                return page
                    .items_start()
                    .gap(SPACE_S3)
                    .child(empty(
                        tr_format!("获取官方版本目录失败：{error}", error = error),
                        cx,
                    ))
                    .child(
                        Button::new("retry-version-manifest", tr!("重试"))
                            .variant(ButtonVariant::Secondary)
                            .on_click(picker.actions.click(PickerAction::Reload)),
                    );
            }
            VersionCatalog::Idle | VersionCatalog::Loading(_) => {
                return page.child(loading_indicator(
                    "version-catalog-loading",
                    tr!("正在读取 Mojang 官方版本目录…"),
                    cx,
                ));
            }
        };

        let query = wizard.query.read(cx).value().trim().to_lowercase();
        let no_results = {
            let empty_state = column()
                .items_start()
                .gap(SPACE_S2)
                .child(empty(tr!("没有匹配的游戏版本，请调整搜索或筛选。"), cx))
                .child(
                    row()
                        .children(wizard.kind.is_some().then(|| {
                            Button::new("search-all-game-versions", tr!("搜索全部版本"))
                                .variant(ButtonVariant::Secondary)
                                .on_click(picker.actions.click(PickerAction::ClearKind))
                        }))
                        .children((!query.is_empty()).then(|| {
                            Button::new("clear-game-version-search", tr!("清除搜索"))
                                .variant(ButtonVariant::Secondary)
                                .on_click(picker.actions.click(PickerAction::ClearQuery))
                        })),
                );
            div().child(
                div()
                    .id("wizard-no-results")
                    .size_full()
                    .overflow_y_scroll()
                    .child(empty_state),
            )
        };
        let filters = std::iter::once(Choice::new(None, tr!("全部")))
            .chain(VersionKind::ALL.map(|kind| Choice::new(Some(kind), kind.label())))
            .collect::<Vec<_>>();
        let label = wizard.kind.map_or(tr!("全部"), VersionKind::label);
        let filter = menu::attach_choices(
            "wizard-version-filter",
            move |open| dropdown("wizard-version-kind", label).selected(open),
            tr!("类型"),
            filters,
            wizard.kind,
            picker.actions.change(|kind| PickerAction::Filter(*kind)),
        );
        let controls = row()
            .flex_shrink_0()
            .mt(units(gap))
            .child(
                div()
                    .w(ui_length(METRIC_VERSION_SEARCH))
                    .min_w_0()
                    .child(search_field(
                        "wizard-version-query",
                        tr!("搜索版本号"),
                        false,
                        &wizard.query,
                        cx,
                    )),
            )
            .child(filter);
        page.child(wheel::Wheel {
            source: wheel::Source {
                owner: cx.weak_entity(),
                id: wizard.query.entity_id(),
                directory,
                query,
                kind: wizard.kind,
                game: wizard.game.clone(),
                pending: wizard.pending_game.as_ref().map(|game| game.id.clone()),
                java: wizard.java_requirement,
                loading_java: wizard
                    .java_request
                    .as_ref()
                    .zip(wizard.game.as_ref())
                    .is_some_and(|(request, game)| request.id == game.id),
                width,
                projection: wheel::Projection::new(height),
            },
            controls,
            no_results,
        })
    }

    pub(super) fn create_loaders(
        &self,
        wizard: &Wizard,
        room: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let picker = self.version_picker(cx);
        let compact = width < 490.;
        let gap = (room * 0.025).clamp(6., 10.);
        let height = if cfg!(target_os = "android") {
            ((room - 64. - 2. * gap) / 3.).clamp(44., 64.)
        } else {
            ((room - 110.) * 0.25).clamp(56., 74.)
        };
        let icon_size = ui_length(if compact {
            ICON_LOADER_COMPACT
        } else {
            ICON_LOADER
        })
        .to_pixels(window.rem_size());
        let colors = palette(cx);
        let changing = wizard.loader_change.is_some();
        let vanilla = wizard
            .loader_game()
            .map_or(VersionKind::Release, |(_, kind)| kind);
        let mut tile = |loader: Loader| {
            let selected = wizard.loader_chosen && wizard.loader == loader;
            let amount = selection_amount(
                ("create-loader-fill", loader as u32).into(),
                selected,
                window,
                cx,
            );
            let available = wizard.loader_available(loader);
            let (state, loading) = wizard.loader_status(loader);
            let label = if !changing && loader == Loader::Vanilla {
                tr!("不装，玩原版")
            } else {
                loader.label()
            };
            let mark = match loader_icon(loader) {
                Some(path) => picture(path, icon_size).into_any_element(),
                None if loader == Loader::Vanilla => {
                    picture(vanilla.icon(), icon_size).into_any_element()
                }
                None => sized_icon(
                    IconName::Package,
                    if compact {
                        ICON_LOADER_COMPACT
                    } else {
                        ICON_LOADER
                    },
                )
                .into_any_element(),
            };
            let show_status = !loading && (!available || changing);
            let status = || {
                TEXT_CAPTION
                    .apply(muted(state.clone(), cx))
                    .min_w_0()
                    .truncate()
            };
            let body = row()
                .w_full()
                .h(units(height))
                .gap(ui_length(if compact { SPACE_S2 } else { SPACE_S4 }))
                .px(ui_length(if compact { SPACE_COMPACT } else { SPACE_S4 }))
                .child(
                    div()
                        .flex_shrink_0()
                        .when(!available, |el| el.opacity(0.45))
                        .child(mark),
                )
                .child(
                    column()
                        .gap_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .text_size(ui_length(if compact {
                                    TEXT_BODY.size
                                } else {
                                    TEXT_H3.size
                                }))
                                .line_height(ui_length(TEXT_H3.line_height))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(label),
                        )
                        .children((show_status && compact).then(status)),
                )
                .children((show_status && !compact).then(status))
                .children(loading.then(|| loading_spinner(ICON_SMALL, cx)))
                .children((amount > 0. && available).then(|| {
                    div()
                        .opacity(amount)
                        .relative()
                        .left(units(4. * (1. - amount)))
                        .child(inline_icon(IconName::Check))
                }));
            let surface = if changing {
                colors.floating_surface()
            } else {
                colors.surface.opacity(0.66)
            };
            let button = Button::animated(
                ("loader", loader as u32),
                format!("{label} · {state}"),
                180,
                move |f| {
                    let base = preview::selection_fill(surface, colors.surface_selected, amount);
                    let ink = if available {
                        colors.text
                    } else if changing {
                        colors.text_muted
                    } else {
                        colors.text_disabled
                    }
                    .blend(colors.on_selected.opacity(amount));
                    div()
                        .w_full()
                        .bg(base.blend(colors.surface_hover.opacity(f.tint)))
                        .g2(Curve::Panel)
                        .text_color(ink)
                        .child(body)
                },
            )
            .full_width()
            .focus_inside(Curve::Panel)
            .selected_in_content(selected)
            .state(ButtonState::disabled_if(!available))
            .on_click(picker.actions.click(PickerAction::Loader(loader)));
            div().min_w_0().child(if selected {
                button.track_focus(&wizard.loader_focus)
            } else {
                button
            })
        };
        let vanilla = tile(Loader::Vanilla);
        let grid = div().grid().w_full().grid_cols(2).gap(units(gap)).children(
            Loader::installable()
                .filter(|&l| l != Loader::Vanilla)
                .map(tile),
        );
        if changing {
            // The detail page already owns its scroll viewport. Keep the build picker
            // accessible even when the installed version has left the current catalog.
            return column()
                .gap(units(gap))
                .child(vanilla)
                .child(grid)
                .children(picker.loader_build_entry(wizard, cx))
                .children(picker.loader_retry(wizard, cx));
        }
        let build = wizard.selected_build().map(|build| {
            row()
                .mt(ui_length(SPACE_S3))
                .gap(ui_length(SPACE_S4))
                .child(TEXT_LABEL.apply(muted(tr_format!("{} 版本", wizard.loader.label()), cx)))
                .child(
                    TEXT_LABEL.apply(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(build.version.clone()),
                    ),
                )
                .child(
                    dropdown("open-loader-picker", tr!("更换"))
                        .track_focus(&wizard.build_focus)
                        .on_click(picker.actions.click(PickerAction::Build)),
                )
        });
        column().flex_1().min_h_0().child(
            div()
                .id("wizard-loader-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    column()
                        .pt(units((room * 0.05).min(22.)))
                        .gap(units(gap))
                        .child(vanilla)
                        .child(grid)
                        .children(build)
                        .children(picker.loader_retry(wizard, cx)),
                ),
        )
    }
}

fn dropdown(id: &'static str, label: &'static str) -> Button {
    Button::with_content(
        id,
        label,
        row()
            .gap(SPACE_S2)
            .child(label)
            .child(inline_icon(IconName::ChevronDown)),
    )
    .tile()
    .variant(ButtonVariant::AccentGhost)
    .padding(SPACE_S2, SPACE_S0)
}
