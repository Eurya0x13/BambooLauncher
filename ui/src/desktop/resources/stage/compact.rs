//! Keep the active project type and destination available while the results scroll.
use super::*;
use crate::desktop::widgets::menu;

pub(super) struct Toolbar {
    kind: f32,
    query: f32,
    pub(super) target: f32,
}

impl Toolbar {
    pub(super) fn fit(width: f32, back: bool, target: bool) -> Self {
        let room = width - if back { 56. } else { 0. };
        // Preserve the back button and a usable query. Below that, move the destination
        // into the same grid as the other filters.
        let label = if target { 550. } else { 396. };
        let kind = if room < label { 38. } else { 174. };
        let available = room - kind - 62.;
        let target = if target && available >= 240. {
            (available - 132.).min(172.)
        } else {
            0.
        };
        let query = available + if target == 0. { 8. } else { -target };
        Self {
            kind,
            query,
            target,
        }
    }
}

impl AppShell {
    pub(super) fn compact_resource_bar(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.resources;
        let kind = state.kind;
        let back = self.resource_back(cx);
        let sizes = Toolbar::fit(width, back.is_some(), kind != ResourceKind::Pack);
        let target = (sizes.target > 0.).then(|| self.resource_target_chip(cx));
        let label = if sizes.query < 264. {
            tr!("搜索")
        } else {
            tr!("搜索名称或关键词")
        };
        if state.query.read(cx).presentation().placeholder().as_ref() != label {
            state
                .query
                .update(cx, |input, cx| input.set_placeholder(label, window, cx));
        }

        let face = chip_face("resource-kind-chip", kind.label(), false, cx);
        let types = menu::attach_choices(
            "compact-resource-kind",
            move |open| {
                if sizes.kind == 38. {
                    Button::icon_only("resource-kind-icon", kind.label(), kind_icon(kind))
                        .variant(ButtonVariant::Outline)
                        .selected(open)
                } else {
                    face(open)
                }
            },
            tr!("资源类型"),
            ResourceKind::ALL.map(|kind| Choice::new(kind, kind.label())),
            kind,
            cx.listener(|view, kind, window, cx| view.change_resource_kind(*kind, window, cx)),
        );
        let expanded = state.filters_expanded;
        #[cfg(target_os = "android")]
        let filter = crate::desktop::staging::filter_toggle(
            "resource-filters",
            expanded,
            state.filter_count(cx),
            cx,
            cx.listener(move |view, _: &gpui_kit::ClickEvent, _, cx| {
                view.resources.filters_expanded = !expanded;
                cx.notify();
            }),
        );
        #[cfg(not(target_os = "android"))]
        let label = if expanded {
            tr!("收起筛选")
        } else {
            tr!("展开筛选")
        };
        #[cfg(not(target_os = "android"))]
        let filter = Button::icon_only("resource-filters", label, IconName::Funnel)
            .variant(ButtonVariant::Outline)
            .selected(expanded || state.filters_active(cx))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.resources.filters_expanded = !expanded;
                cx.notify();
            }));

        row()
            .gap(ui_length(SPACE_S2))
            .children(back)
            .child(div().w(units(sizes.kind)).flex_none().child(types))
            .child(div().min_w_0().flex_1().child(search_field_on(
                "resource-query",
                tr!("搜索"),
                false,
                &state.query,
                palette(cx).floating_surface(),
                cx,
            )))
            .children(target.map(|menu| div().w(units(sizes.target)).flex_none().child(menu)))
            .child(filter)
    }
}

/// Tab moves between release controls that may be taller together than the viewport.
#[derive(IntoElement)]
pub(super) struct ReleaseRow {
    pub(super) key: &'static str,
    pub(super) row: Div,
    pub(super) scroll: ListState,
}

impl gpui_kit::RenderOnce for ReleaseRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scope = window.use_keyed_state(self.key, cx, |_, cx| {
            (
                cx.focus_handle().tab_stop(false),
                std::cell::Cell::new(false),
            )
        });
        let (focus, previous) = scope.read(cx);
        let focused = focus.contains_focused(window, cx);
        let entering = !previous.replace(focused) && focused && window.last_input_was_keyboard();

        self.row.track_focus(focus).when(entering, |row| {
            row.on_children_prepainted(move |children, window, cx| {
                let Some(field) = children.first().copied() else {
                    return;
                };
                // ListState is borrowed by the enclosing list during prepaint.
                let scroll = self.scroll.clone();
                let pad = units(8.).to_pixels(window.rem_size());
                window.defer(cx, move |window, _| {
                    let visible = scroll.viewport_bounds();
                    let above = field.top() - visible.top() - pad;
                    let below = field.bottom() - visible.bottom() + pad;
                    let delta = if above < px(0.) {
                        above
                    } else {
                        below.max(px(0.))
                    };
                    if delta.abs() > px(0.5) && !scroll.is_scrollbar_dragging() {
                        scroll.scroll_by(delta);
                        window.request_animation_frame();
                    }
                });
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_toolbars_move_the_target_out_before_the_query_collapses() {
        for width in 256..=900 {
            for back in [true, false] {
                let room = width as f32 - if back { 56. } else { 0. };
                let bar = Toolbar::fit(width as f32, back, true);
                assert!(bar.query >= 108.);
                assert_eq!(bar.target == 0., room < 340.);
                let fixed = if bar.target == 0. { 54. } else { 62. };
                assert_eq!(bar.kind + bar.query + bar.target + fixed, room);
            }
        }
    }

    #[test]
    fn narrow_resource_bar_keeps_the_destination_and_search_visible() {
        for (w, h, scale) in [(760., 480., 1.5), (880., 640., 1.25), (1280., 480., 1.5)] {
            let width = Layout::new(w, h, scale, false).inner() / scale;
            for back in [true, false] {
                let pack = Toolbar::fit(width, back, false);
                assert!(pack.kind >= 172. && pack.query >= 160.);
                let asset = Toolbar::fit(width, back, true);
                assert!(asset.target >= 172. && asset.query >= 132.);
            }
        }
    }
}
