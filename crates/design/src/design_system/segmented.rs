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

/// The space between the group and the marker of a plain segmented control.
const MARKER_INSET: Pixels = METRIC_SEGMENTED_INSET;

/// The padding of a picker. On touch the focus ring of a cell fills it exactly.
fn picker_inset() -> Pixels {
    if cfg!(target_os = "android") {
        Curve::focus_outset()
    } else {
        SPACE_S1
    }
}

/// Picker controls share a full-size button face and one inset on either side.
pub struct PickerBar;

impl PickerBar {
    pub fn height() -> Pixels {
        BUTTON_MEDIUM + picker_inset() * 2.
    }

    /// Keep the space between painted faces inside the button's hit target.
    pub fn item(button: Button) -> Button {
        #[cfg(not(target_os = "android"))]
        let button = button.padding(Pixels::ZERO, SPACE_S1);
        button.full_width().focus_inside(Curve::Control)
    }

    pub fn segmented(
        id: &'static str,
        label: &'static str,
        items: &[(Option<IconName>, &'static str)],
        selected: usize,
        on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Stateful<Div> {
        group(id, label, items, selected, on_select, cx, true)
    }
}

pub fn segmented(
    id: &'static str,
    label: &'static str,
    items: &[(Option<IconName>, &'static str)],
    selected: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    group(id, label, items, selected, on_select, cx, false)
}

fn group(
    id: &'static str,
    label: &'static str,
    items: &[(Option<IconName>, &'static str)],
    selected: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
    picker: bool,
) -> Stateful<Div> {
    let colors = palette(cx);
    let touch_picker = picker && cfg!(target_os = "android");
    let padding = picker_inset();
    let curve = Curve::control_inset(if touch_picker { padding } else { MARKER_INSET });
    // A picker cell is as large as its marker. Other cells fill the height of the group.
    let focus = if touch_picker { curve } else { Curve::Control };
    let mut marker = Indicator::new(id, selected, false, colors.surface);
    marker.curve = curve;
    let on_select = Rc::new(on_select);
    let height = BUTTON_MEDIUM;
    let inset = if picker { Pixels::ZERO } else { MARKER_INSET };

    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .relative()
        .flex()
        .flex_shrink_0()
        .when(picker, |group| {
            if touch_picker {
                // Radii and focus strokes ignore the text scale, so this must too.
                group.p(padding).gap(padding)
            } else {
                group.p(ui_length(padding)).gap(ui_length(padding))
            }
        })
        .rounded(RADIUS_CONTROL)
        .bg(colors.control_surface())
        .g2(Curve::Control)
        .child(marker.clone())
        .children(items.iter().enumerate().map(|(index, &(glyph, text))| {
            let active = index == selected;
            let marker = marker.clone();
            let on_select = Rc::clone(&on_select);

            Button::animated((id, index), text, 160, move |motion| {
                let style = if picker { TEXT_ACTION } else { TEXT_LABEL };
                style
                    .apply(div())
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(SPACE_S2)
                    .h(ui_length(height))
                    .px(SPACE_S3)
                    .when(picker, |face| face.px(ui_length(SPACE_S3)))
                    .whitespace_nowrap()
                    .child({
                        let slot = div().absolute().inset(inset);
                        let feedback = motion.hover.max(motion.depth.clamp(0., 1.));

                        if active {
                            slot.child(marker.target())
                        } else {
                            slot.bg(colors.surface_hover.opacity(feedback)).g2(curve)
                        }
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
            .focus_curve(focus)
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
    curve: Curve,
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Indicator {
    pub fn new(id: &'static str, selection: usize, underline: bool, color: Hsla) -> Self {
        Self {
            id,
            selection,
            underline,
            color,
            curve: Curve::control_inset(MARKER_INSET),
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
                        let ms = if !cfg!(target_os = "android") {
                            [180, 160][i]
                        } else if self.underline {
                            [360, 300][i]
                        } else {
                            260
                        };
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
                    self.curve.paint(rect, self.color, window);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}
