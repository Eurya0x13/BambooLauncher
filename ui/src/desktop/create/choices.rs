mod wheel;

use super::*;
use crate::design_system::{Choice, selection_amount, settle_offset, sized_icon};
use crate::desktop::{
    catalog::loader_icon,
    staging::{FilterPlacement, ToolbarSearch, fit_title, line_width, units},
    widgets::{menu, picture},
};
use bamboo_ui_widgets::card::choice::{OptionTile, Selection};
use gpui_kit::{Div, Pixels, px};
use std::time::Duration;

/// Vanilla spans the first row. A right tile and the next row's left tile
/// move together. The last diagonal settles with the step.
fn loader_offset(elapsed: Option<Duration>, index: usize, count: usize) -> Pixels {
    let Some(elapsed) = elapsed else {
        return Pixels::ZERO;
    };
    let diagonal = if index == 0 { 0 } else { 1 + index / 2 };
    let stagger = MOTION_NORMAL.saturating_sub(MOTION_PAGE);
    let delay = stagger * diagonal as u32 / count.div_ceil(2) as u32;
    let t = elapsed.saturating_sub(delay).as_secs_f32() / MOTION_PAGE.as_secs_f32();
    SPACE_TIGHT * settle_offset(t.min(1.))
}

impl AppShell {
    pub(super) fn create_choices(
        &self,
        wizard: &Wizard,
        height: Pixels,
        width: f32,
        elapsed: Option<Duration>,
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
        let phone = self.appearance.compact;
        let heading = (room * 0.11).clamp(if phone || room < 220. { 28. } else { 36. }, 56.);
        let page = column().size_full().min_h_0().gap_0().child(
            div()
                .flex_shrink_0()
                .child(fit_title(title, width, heading, window, cx)),
        );

        let page = if wizard.step == Step::Game {
            page.child(self.create_versions(wizard, room - heading, width, window, cx))
        } else {
            page.child(self.create_loaders(wizard, room - heading, width, elapsed, window, cx))
        };
        if available >= room {
            return page;
        }

        div().size_full().child(
            div()
                .id("wizard-small-viewport")
                .size_full()
                .child(page.h(units(room)))
                .map(crate::design_system::elastic_viewport),
        )
    }

    fn create_versions(
        &self,
        wizard: &Wizard,
        room: f32,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let picker = self.version_picker(cx);
        let top = if self.appearance.compact {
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
                    .gap(ui_length(SPACE_S3))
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
                .gap(ui_length(SPACE_S2))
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
                    .child(empty_state)
                    .map(crate::design_system::elastic_viewport),
            )
        };
        let filters = std::iter::once(Choice::new(None, tr!("全部")))
            .chain(VersionKind::ALL.map(|kind| Choice::new(Some(kind), kind.label())))
            .collect::<Vec<_>>();
        // The picker lifts its trigger while opening. Reserve the longest translated
        // choice so both the search field and the trigger keep their original bounds.
        let place = FilterPlacement::Toolbar;
        let span = filters
            .iter()
            .map(|item| place.width(&item.text(), window))
            .fold(0., f32::max);
        let label = wizard.kind.map_or(tr!("全部"), VersionKind::label);
        let face = place.face("wizard-version-kind", label, false, false, cx);
        let index = filters
            .iter()
            .position(|item| item.value == wizard.kind)
            .unwrap_or_default();
        let filter = menu::attach_choices(
            "wizard-version-filter",
            move |open| face(open, index),
            tr!("类型"),
            filters,
            wizard.kind,
            picker.actions.change(|kind| PickerAction::Filter(*kind)),
        );
        let search = ToolbarSearch::new("wizard-version-query", tr!("搜索版本号"), &wizard.query);
        let controls = row()
            .w_full()
            .flex_shrink_0()
            .gap(ui_length(SPACE_S2))
            .mt(units(gap))
            .child(
                search
                    .render(false)
                    .min_w_0()
                    .flex_1()
                    .max_w(ui_length(METRIC_VERSION_SEARCH)),
            )
            .child(div().flex_none().w(units(span)).child(filter));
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
        elapsed: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let picker = self.version_picker(cx);
        let compact = width < 490.;
        let gap = (room * 0.025).clamp(6., 10.);
        let height = if self.appearance.compact {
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
        let changing = wizard.loader_change.is_some();
        let vanilla = wizard
            .loader_game()
            .map_or(VersionKind::Release, |(_, kind)| kind);
        let count = Loader::installable().count();
        let mut tile = |index: usize, loader: Loader| {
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
            let button = OptionTile {
                selection: Selection {
                    active: selected,
                    amount,
                },
                compact,
                height,
                content_offset: loader_offset(elapsed, index, count),
                available,
                loading,
                on_panel: changing,
            }
            .button(("loader", loader as u32), label, state, mark, cx)
            .on_click(picker.actions.click(PickerAction::Loader(loader)));
            div().min_w_0().child(if selected {
                button.track_focus(&wizard.loader_focus)
            } else {
                button
            })
        };
        let vanilla = tile(0, Loader::Vanilla);
        let grid = div().grid().w_full().grid_cols(2).gap(units(gap)).children(
            Loader::installable()
                .filter(|&l| l != Loader::Vanilla)
                .enumerate()
                .map(|(index, loader)| tile(index + 1, loader)),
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
        column().flex_1().min_h_0().child(
            div()
                .id("wizard-loader-scroll")
                .flex_1()
                .min_h_0()
                .child(
                    column()
                        .pt(units((room * 0.05).min(22.)))
                        .gap(units(gap))
                        .child(vanilla)
                        .child(grid)
                        .children(picker.loader_build_entry(wizard, cx))
                        .children(picker.loader_retry(wizard, cx)),
                )
                .map(crate::design_system::elastic_viewport),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::transition::Transition;
    use super::*;
    use std::time::Instant;

    #[test]
    fn loader_tiles_follow_the_step_clock_and_never_restart_after_reduced_motion() {
        let start = Instant::now();
        let mut step = Transition::new(0., false, start);
        let first = step.update(1., false, start, false);
        assert_eq!(first.step_elapsed, Some(Duration::ZERO));
        let now = start + MOTION_PAGE / 4;
        let elapsed = step.update(1., false, now, false).step_elapsed;

        for count in [5, 7] {
            let offset = |index| loader_offset(elapsed, index, count);
            assert!(offset(0) < offset(1));
            assert!(offset(1) < offset(2));
            assert_eq!(offset(2), offset(3));
            assert!(offset(3) < offset(4));
            assert!(loader_offset(Some(MOTION_PAGE / 2), 0, count) < Pixels::ZERO);
            assert_eq!(
                loader_offset(Some(MOTION_NORMAL), count - 1, count),
                Pixels::ZERO
            );
        }

        assert_eq!(step.update(1., false, now, false).step_elapsed, elapsed);
        assert!(step.update(1., false, now, true).step_elapsed.is_none());
        let resumed = step.update(1., false, now, false);
        assert_eq!(loader_offset(resumed.step_elapsed, 4, 5), Pixels::ZERO);
    }
}
