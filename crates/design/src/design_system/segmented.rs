//! A group of exclusive choices with one sliding marker.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, Stateful, StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
    fill, point, px, size,
};

use super::tokens::*;
use super::{Button, Continuous, Curve, IconName, Spring, control_glyph, palette};

pub fn segmented(
    id: &'static str,
    label: &'static str,
    items: &[(Option<IconName>, &'static str)],
    selected: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let marker = Indicator::new(id, selected, false, colors.surface);
    let on_select = Rc::new(on_select);
    let height = if cfg!(target_os = "android") {
        40.
    } else {
        32.
    };

    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .relative()
        .flex()
        .flex_shrink_0()
        .p(px(2.))
        .rounded(RADIUS_CONTROL)
        .border(STROKE_DIVIDER)
        .border_color(colors.border)
        .bg(colors.surface_hover)
        .g2(Curve::Control)
        .child(marker.clone())
        .children(items.iter().enumerate().map(|(index, &(glyph, text))| {
            let active = index == selected;
            let marker = marker.clone();
            let on_select = Rc::clone(&on_select);

            Button::animated((id, index), text, 160, move |motion| {
                TEXT_LABEL
                    .apply(div())
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(SPACE_S2)
                    .h(ui_length(px(height)))
                    .px(SPACE_S3)
                    .whitespace_nowrap()
                    .when(active, |face| face.child(marker.target()))
                    .when(!active, |face| {
                        face.bg(colors.surface.opacity(motion.hover * 0.5))
                            .g2(Curve::Chip)
                    })
                    .text_color(if active {
                        colors.accent
                    } else {
                        colors.text_muted
                    })
                    .children(glyph.map(|glyph| {
                        control_glyph(glyph, ICON_INLINE).size(ui_length(ICON_INLINE))
                    }))
                    .child(text)
            })
            .layout_scale(0.8)
            .selected_in_content(active)
            .on_click(move |_, window, cx| {
                if !active {
                    on_select(&index, window, cx);
                }
            })
        }))
}

/// The marker is painted behind the buttons, using the active button's actual
/// prepaint bounds. Labels and update counts can change size in any language.
#[derive(IntoElement, Clone)]
pub struct Indicator {
    id: &'static str,
    selection: usize,
    underline: bool,
    color: Hsla,
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Indicator {
    pub fn new(id: &'static str, selection: usize, underline: bool, color: Hsla) -> Self {
        Self {
            id,
            selection,
            underline,
            color,
            measured: Rc::default(),
        }
    }

    pub fn target(self) -> impl IntoElement {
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
        let position = window.with_element_namespace(self.id, |window| {
            window.use_keyed_state("indicator", cx, |_, _| {
                Cell::<Option<(usize, [Spring; 2])>>::default()
            })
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
