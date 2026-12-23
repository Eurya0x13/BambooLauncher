//! Instance library controls share the home toolbar's compact landscape layout.
use super::*;
use crate::design_system::{Continuous, Curve};
use crate::desktop::home::{effects::glyph, palette};
use gpui_kit::component::{input::Input, select::Select};
use gpui_kit::{KeyDownEvent, base::GlobalState};

use crate::design_system::Spring;
use gpui_kit::{Bounds, Hsla, Pixels, RenderOnce, canvas, fill, point, size};
use std::{cell::Cell, rc::Rc, time::Duration, time::Instant};

impl AppShell {
    pub(in crate::desktop) fn instance_keys(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = e.keystroke.modifiers;
        if self.route != Route::Instances
            || self.home.composer.is_some()
            || self.overlay.is_some()
            || GlobalState::is_in_deferred_context(cx)
            || mods.control
            || mods.alt
            || mods.platform
            || e.keystroke.key != "/"
        {
            return;
        }

        let query = self.instance_list.query.focus_handle(cx);
        if !query.is_focused(window) {
            query.focus(window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn instance_search(&self, window: &Window, cx: &App) -> Div {
        let c = palette(cx);
        let query = &self.instance_list.query;
        let focus = query.focus_handle(cx).is_focused(window);
        let hint = !cfg!(target_os = "android") && !focus && query.read(cx).value().is_empty();
        let bg = if focus {
            c.surface
        } else {
            c.surface_hover.opacity(0.66)
        };

        div()
            .relative()
            .w_full()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(bg.opacity(self.appearance.workspace_surface_opacity()))
                    .border_1()
                    .border_color(if focus { c.accent } else { c.border })
                    .g2(Curve::Control),
            )
            .child(
                Input::new(query)
                    .id("instance-query")
                    .accessibility_id("instance-query")
                    .aria_label(tr!("搜索实例"))
                    .appearance(false)
                    .prefix(div().text_color(c.text_muted).child(glyph(
                        IconName::Search,
                        16.,
                        0.,
                        1.,
                    )))
                    .cleanable(true)
                    .rounded(px(10.))
                    .h(ui_length(px(38.)))
                    .w_full()
                    .text_color(c.text)
                    .text_size(ui_length(px(14.)))
                    .border_1()
                    .border_color(gpui_kit::transparent_black()),
            )
            .when(hint, |el| {
                el.child(
                    div()
                        .absolute()
                        .right(px(10.))
                        .top(ui_length(px(8.)))
                        .w(ui_length(px(20.)))
                        .h(ui_length(px(22.)))
                        .rounded(px(6.))
                        .text_center()
                        .text_color(c.text_muted)
                        .text_size(ui_length(px(13.)))
                        .line_height(ui_length(px(20.)))
                        .border_1()
                        .border_color(c.border)
                        .bg(c.surface)
                        .g2(Curve::Chip)
                        .child("/"),
                )
            })
    }

    pub(super) fn instance_group(&self, window: &Window, cx: &App) -> Div {
        let c = palette(cx);
        let filter = &self.instance_list.organizer.filter;
        let focus = filter.focus_handle(cx).is_focused(window);
        let group = matches!(
            filter.read(cx).selected_value(),
            Some(organize::Filter::Group(_))
        );

        div()
            .w(ui_length(px(if group { 158. } else { 114. })))
            .child(
                Select::new(filter)
                    .id("instance-group-filter")
                    .accessibility_label(tr!("实例分组"))
                    .placeholder(tr!("全部分组"))
                    .appearance(false)
                    .menu_width(px(220.))
                    .h(ui_length(BUTTON_MEDIUM))
                    .text_size(ui_length(px(15.)))
                    .text_color(c.text)
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c.accent.opacity(if focus { 1. } else { 0. })),
            )
    }

    pub(super) fn create_instance_action(&self, short: bool, cx: &Context<Self>) -> Button {
        let c = palette(cx);
        let label = tr!("新建实例");
        Button::animated("new-instance", label, 250, move |f| {
            row()
                .gap(SPACE_S2)
                .px(ui_length(px(if short { 12. } else { 16. })))
                .h(ui_length(px(if short { 38. } else { 41. })))
                .rounded(px(10.))
                .border_1()
                .border_color(c.text)
                .bg(c.text.opacity(f.tint))
                .g2(Curve::Control)
                .text_color(if f.tint > 0.48 { c.canvas } else { c.text })
                .text_size(ui_length(px(if short { 14. } else { 15. })))
                .child(glyph(IconName::Plus, 17., f.hover * 90., 1.))
                .child(label)
        })
        .track_focus(&self.instance_list.create_focus)
        .on_click(cx.listener(|view, _, window, cx| view.compose_home(None, window, cx)))
    }
}

/// The marker is painted behind the buttons, using the active button's actual
/// prepaint bounds. Labels and update counts can change size in any language.
#[derive(IntoElement, Clone)]
pub(super) struct Indicator {
    selection: usize,
    underline: bool,
    color: Hsla,
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Indicator {
    pub(super) fn new(selection: usize, underline: bool, color: Hsla) -> Self {
        Self {
            selection,
            underline,
            color,
            measured: Rc::default(),
        }
    }

    pub(super) fn target(self) -> impl IntoElement {
        canvas(
            move |bounds, _, _| self.measured.set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

impl RenderOnce for Indicator {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = if self.underline {
            "scope-bar"
        } else {
            "view-slide"
        };
        let position = window.use_keyed_state(id, cx, |_, _| {
            Cell::<Option<(usize, [Spring; 2])>>::default()
        });

        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let Some(tab) = self.measured.get() else {
                    return;
                };
                let now = Instant::now();
                let state = position.read(cx);
                let target = [
                    f32::from(tab.left() - bounds.left()),
                    f32::from(tab.size.width),
                ];
                let tracks = std::array::from_fn(|i| {
                    if let Some((old, prev)) = state.get()
                        && !cx.reduce_motion()
                        && (old != self.selection || prev[i].target() == target[i])
                    {
                        let ms = if self.underline { [360, 300][i] } else { 260 };
                        return prev[i].aim(target[i], now, Duration::from_millis(ms));
                    }
                    Spring::rest(target[i], now)
                });
                state.set(Some((self.selection, tracks)));
                if tracks.iter().any(|track| track.moving(now)) {
                    window.request_animation_frame();
                }

                let [left, width] = tracks.map(|s| px(s.position(now)));
                let height = if self.underline {
                    px(2.5)
                } else {
                    tab.size.height
                };
                let at = point(bounds.left() + left, tab.bottom() - height);
                let rect = Bounds::new(at, size(width, height));
                if self.underline {
                    window.paint_quad(fill(rect, self.color));
                } else {
                    Curve::Chip.paint(rect, self.color, window);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}
