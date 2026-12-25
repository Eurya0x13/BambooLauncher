use std::{cell::Cell, rc::Rc, time::Duration, time::Instant};

use gpui_kit::assets::IconName;
use gpui_kit::base::{ElementExt as _, Switch, Tab, Tabs};
use gpui_kit::component::{Icon, Sizable as _, scroll::Scrollbar, spinner::Spinner};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, BoxShadow, Div, ElementId, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, PathBuilder,
    Pixels, Refineable as _, RenderOnce, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, UniformList,
    UniformListScrollHandle, Window, accesskit::Toggled, canvas, div, fill, linear_color_stop,
    linear_gradient, point, px, relative, size, transparent_black, white,
};

use super::{
    Continuous, Curve, Spring, control_glyph,
    motion::{Transition, selection_amount},
    palette, press,
    tokens::*,
};

/// An inset separator. Edge variants overlay a relatively positioned row.
#[derive(IntoElement)]
pub enum Divider {
    Top,
    Bottom,
    Inline,
}

impl RenderOnce for Divider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = palette(cx);
        let opacity = if c.canvas.l < 0.5 { 0.11 } else { 0.085 };
        let line = div()
            .flex_none()
            .w_full()
            .h(px(1. / window.scale_factor()))
            .bg(c.text.opacity(opacity));

        match self {
            Self::Top => line.absolute().left_0().top_0(),
            Self::Bottom => line.absolute().left_0().bottom_0(),
            Self::Inline => line,
        }
    }
}

pub fn tabs(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    surface_opacity: f32,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let colors = palette(cx);
    let hover = colors.surface_hover.opacity(surface_opacity);
    let android = cfg!(target_os = "android");
    let on_select = Rc::new(on_select);
    let measured = Rc::new(Cell::new(None));
    let tabs = Tabs::new(id)
        .flex()
        .flex_row()
        .gap(if android { SPACE_S1 } else { SPACE_S6 })
        .when(android, |tabs| tabs.flex_shrink_0())
        .children(labels.iter().enumerate().map(|(index, &label)| {
            let on_select = Rc::clone(&on_select);
            let is_selected = index == selected;
            let measured = Rc::clone(&measured);

            TEXT_ACTION.apply(
                Tab::new(index)
                    .accessibility_label(label)
                    .set_position(index + 1, labels.len())
                    .selected(is_selected)
                    .when_else(
                        android,
                        |tab| tab.min_h(BUTTON_LARGE),
                        |tab| tab.min_h(ui_length(BUTTON_MEDIUM)),
                    )
                    // Desktop labels share the page's left edge with its title.
                    .px(if android { SPACE_S3 } else { Pixels::ZERO })
                    .when(cfg!(target_os = "android"), |tab| {
                        tab.flex_shrink_0().whitespace_nowrap()
                    })
                    .when_else(
                        android,
                        |tab| tab.border_b(STROKE_FOCUS),
                        |tab| {
                            tab.border(STROKE_FOCUS)
                                .g2_stroke(Curve::Control, STROKE_FOCUS)
                        },
                    )
                    .border_color(transparent_black())
                    .text_color(colors.text_muted)
                    .cursor_pointer()
                    .when(!is_selected, |tab| {
                        tab.hover(move |style| {
                            if android {
                                style.text_color(colors.accent).bg(hover)
                            } else {
                                style.text_color(colors.text)
                            }
                        })
                    })
                    .focus_visible(move |style| {
                        if !android {
                            return style.border_color(colors.focus_ring);
                        }

                        style.shadow(vec![BoxShadow {
                            color: colors.focus_ring,
                            offset: point(Pixels::ZERO, Pixels::ZERO),
                            blur_radius: Pixels::ZERO,
                            spread_radius: STROKE_FOCUS,
                            inset: android,
                        }])
                    })
                    .styles(|styles| styles.selected(|style| style.text_color(colors.accent)))
                    .when(is_selected, |tab| {
                        tab.relative()
                            .on_prepaint(move |bounds, _, _| measured.set(Some(bounds)))
                    })
                    .on_click(move |_, window, cx| on_select(&index, window, cx))
                    .child(label),
            )
        }));

    UnderlinedTabs {
        id,
        tabs,
        selected,
        measured,
        color: colors.accent,
    }
}

#[derive(IntoElement)]
struct UnderlinedTabs {
    id: &'static str,
    tabs: Tabs,
    selected: usize,
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
    color: Hsla,
}

#[derive(Clone, Copy)]
struct TabUnderline {
    selected: usize,
    left: Spring,
    width: Spring,
}

impl TabUnderline {
    fn position(self, now: Instant) -> (Pixels, Pixels) {
        (
            gpui_kit::px(self.left.position(now)),
            gpui_kit::px(self.width.position(now)),
        )
    }

    fn retarget(
        previous: Option<Self>,
        selected: usize,
        target: (Pixels, Pixels),
        now: Instant,
        reduced: bool,
    ) -> Self {
        let (x, w) = (f32::from(target.0), f32::from(target.1));
        if let Some(old) = previous
            && !reduced
        {
            if old.selected != selected {
                return Self {
                    selected,
                    left: old.left.aim(x, now, MOTION_NORMAL),
                    width: old.width.aim(w, now, MOTION_NORMAL),
                };
            }

            // A resize, font or language change should follow layout immediately.
            if old.left.target() == x && old.width.target() == w {
                return old;
            }
        }

        Self {
            selected,
            left: Spring::rest(x, now),
            width: Spring::rest(w, now),
        }
    }
}

fn reveal_tab(left: Pixels, width: Pixels, viewport: Pixels) -> Pixels {
    if left < Pixels::ZERO || width > viewport {
        -left
    } else {
        (viewport - left - width).min(Pixels::ZERO)
    }
}

#[test]
fn tab_reveal_only_moves_as_far_as_the_clipped_edge() {
    use gpui_kit::px;

    assert_eq!(reveal_tab(px(16.), px(60.), px(120.)), px(0.));
    assert_eq!(reveal_tab(px(-8.), px(60.), px(120.)), px(8.));
    assert_eq!(reveal_tab(px(72.), px(60.), px(120.)), px(-12.));
    assert_eq!(reveal_tab(px(32.), px(144.), px(120.)), px(-32.));
}

impl RenderOnce for UnderlinedTabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let position = window.with_element_namespace(self.id, |window| {
            window.use_keyed_state("underline", cx, |_, _| {
                Cell::<Option<TabUnderline>>::new(None)
            })
        });
        let viewport = cfg!(target_os = "android").then(|| {
            window.with_element_namespace(self.id, |window| {
                window.use_keyed_state("tab-viewport", cx, |_, _| {
                    (ScrollHandle::new(), Cell::new(None::<Pixels>))
                })
            })
        });
        let Self {
            tabs,
            selected,
            measured,
            color,
            ..
        } = self;

        div()
            .relative()
            .id(self.id)
            .min_w_0()
            .when_some(viewport.as_ref(), |strip, state| {
                strip
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&state.read(cx).0)
            })
            .child(tabs)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let tab = measured.get()?;
                        let to = (tab.left() - bounds.left(), tab.size.width);
                        let now = Instant::now();
                        let state = position.read(cx);
                        // Only reveal on navigation or resize. A swipe must be free to
                        // move the active label off screen until the next selection.
                        if let Some(viewport) = &viewport {
                            let (handle, last_width) = viewport.read(cx);
                            let width = bounds.size.width;
                            let changed = last_width.replace(Some(width)) != Some(width)
                                || state.get().is_none_or(|old| old.selected != selected);
                            if changed {
                                let mut offset = handle.offset();
                                let shift = reveal_tab(to.0 + offset.x, to.1, width);
                                if shift != Pixels::ZERO {
                                    offset.x += shift;
                                    handle.set_offset(offset);
                                    window.request_animation_frame();
                                }
                            }
                        }
                        let underline = TabUnderline::retarget(
                            state.get(),
                            selected,
                            to,
                            now,
                            cx.reduce_motion(),
                        );
                        state.set(Some(underline));

                        if underline.left.moving(now) || underline.width.moving(now) {
                            window.request_animation_frame();
                        }

                        let (left, width) = underline.position(now);

                        Some(Bounds::new(
                            point(bounds.left() + left, bounds.bottom() - STROKE_FOCUS),
                            size(width, STROKE_FOCUS),
                        ))
                    },
                    move |_, underline, window, _| {
                        if let Some(underline) = underline {
                            window.paint_quad(fill(underline, color));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    mixed: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> CheckBox {
    CheckBox {
        id: id.into(),
        label: label.into(),
        checked,
        mixed,
        disabled,
        tile: false,
        on_change: Rc::new(on_change),
        style: StyleRefinement::default(),
        children: Vec::new(),
    }
    .min_h(CONTROL_DESKTOP_MIN_TARGET)
    .min_w(CONTROL_DESKTOP_MIN_TARGET)
    .items_center()
    .justify_center()
}

type CheckHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct CheckBox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    mixed: bool,
    disabled: bool,
    tile: bool,
    on_change: CheckHandler,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl CheckBox {
    /// Fill the entire option row while retaining a single keyboard and pointer target.
    pub fn tile(mut self) -> Self {
        self.tile = true;
        self.flex_1()
            .min_w_0()
            .min_h(ui_length(BUTTON_MEDIUM))
            .px(ui_length(SPACE_S3))
            .py(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_S2))
            .justify_start()
    }
}

impl gpui_kit::Styled for CheckBox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui_kit::ParentElement for CheckBox {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn check_glyph(side: Pixels, amount: f32, mixed: bool, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if amount <= 0.01 {
                return;
            }

            let s = f32::from(side);
            let xy = |x: f32, y: f32| bounds.origin + point(px(s * x), px(s * y));
            let mut path = PathBuilder::stroke(px((s * 0.125).max(1.5)));
            if mixed {
                let half = 0.27 * amount;
                path.move_to(xy(0.5 - half, 0.5));
                path.line_to(xy(0.5 + half, 0.5));
            } else {
                let a = (amount * 2.6).min(1.);
                let b = (amount * 1.65 - 0.65).max(0.);
                path.move_to(xy(0.21, 0.51));
                path.line_to(xy(0.21 + 0.20 * a, 0.51 + 0.20 * a));
                if b > 0. {
                    path.line_to(xy(0.41 + 0.38 * b, 0.71 - 0.40 * b));
                }
            }

            if let Ok(shape) = path.build() {
                window.paint_path(shape, color.opacity(amount.clamp(0., 1.)));
            }
        },
    )
    .size(side)
}

impl RenderOnce for CheckBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let active = self.checked || self.mixed;
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let show_focus = !self.disabled
            && focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let amount = selection_amount(
            (self.id.clone(), "checkbox-fill").into(),
            active,
            window,
            cx,
        );
        let (surface, border, ink) = if self.disabled {
            (
                colors.surface_disabled,
                colors.border_control,
                colors.text_disabled,
            )
        } else {
            (
                colors.surface.blend(colors.accent.opacity(amount)),
                colors.border_control.blend(colors.accent.opacity(amount)),
                colors.on_accent,
            )
        };
        let box_size = ICON_SMALL;
        let indicator = div()
            .relative()
            .flex_shrink_0()
            .size(box_size)
            .flex()
            .items_center()
            .justify_center()
            .border(STROKE_CONTROL)
            .border_color(border)
            .bg(surface)
            .g2_stroke(Curve::Thumb, STROKE_CONTROL)
            .child(check_glyph(
                box_size,
                amount,
                self.mixed && !self.checked,
                ink,
            ))
            .when(show_focus, |box_el| {
                let ring = Curve::Thumb.focus_ring();
                box_el.child(focus_outline(colors.focus_ring).g2_stroke(ring, STROKE_FOCUS))
            });
        let next = !self.checked;
        let on_click = Rc::clone(&self.on_change);
        let on_key = self.on_change;
        let disabled = self.disabled;

        let toggled = if self.mixed && !self.checked {
            Toggled::Mixed
        } else if self.checked {
            Toggled::True
        } else {
            Toggled::False
        };
        let tile = self.tile.then(|| {
            let (f, sensor) =
                press::feedback(self.id.clone(), MOTION_FAST, cx.reduce_motion(), window, cx);
            let base = colors.canvas.blend(colors.surface_selected.opacity(amount));
            let (fill, ink) = if disabled {
                (colors.surface_disabled, colors.text_disabled)
            } else if active {
                (
                    colors.accent_layer(base, f.tint, f.depth),
                    colors.on_selected,
                )
            } else {
                (colors.state_layer(base, f.tint, f.depth), colors.text)
            };

            (fill, ink, sensor)
        });
        let mut root = div()
            .id(self.id)
            .role(Role::CheckBox)
            .when_some(tile, |el, (fill, ink, sensor)| {
                el.relative()
                    .bg(fill)
                    .g2(Curve::Control)
                    .text_color(ink)
                    .child(sensor)
            })
            .aria_label(self.label)
            .aria_toggled(toggled)
            .flex()
            .flex_row()
            .track_focus(&focus)
            .when(!disabled, |el| {
                el.cursor_pointer()
                    .on_click(move |_, window, cx| on_click(&next, window, cx))
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        let key = event.keystroke.key.as_str();
                        if key == "space" || key == "enter" {
                            cx.stop_propagation();
                            on_key(&next, window, cx);
                        }
                    })
            })
            .child(indicator)
            .children(self.children);
        root.style().refine(&self.style);
        root
    }
}

pub fn labeled_checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = label.into();

    checkbox(id, label.clone(), checked, false, disabled, on_change)
        .when_else(
            cfg!(target_os = "android"),
            |el| el.min_h(BUTTON_MEDIUM),
            |el| el.min_h(ui_length(BUTTON_MEDIUM)),
        )
        .justify_start()
        .gap(SPACE_S1)
        .child(TEXT_LABEL.centered_label(div(), label, 1.0))
}

pub fn choice_mark(selected: bool, cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .size(ICON_SMALL)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .when(selected, |mark| {
            mark.bg(colors.accent)
                .g2(Curve::Thumb)
                .text_color(colors.on_accent)
                .child(Icon::new(IconName::Check).with_size(SPACE_S3))
        })
}

pub fn checkbox_mark(checked: bool, cx: &App) -> Div {
    choice_mark(checked, cx).when(!checked, |mark| {
        mark.border(STROKE_CONTROL)
            .border_color(palette(cx).border_control)
            .g2_stroke(Curve::Thumb, STROKE_CONTROL)
    })
}

pub fn toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Toggle {
        id: id.into(),
        label: label.into(),
        checked,
        disabled,
        on_change: Box::new(on_change),
    }
}

type ToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
struct Toggle {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    on_change: ToggleHandler,
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let show_focus = focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let amount = selection_amount(self.id.clone(), self.checked, window, cx);
        let (motion, sensor) =
            press::feedback(self.id.clone(), MOTION_FAST, cx.reduce_motion(), window, cx);
        let (surface, border, thumb, mark) = if self.disabled {
            (
                colors.surface_disabled,
                colors.border_control,
                colors.text_disabled,
                colors.surface_disabled,
            )
        } else {
            let off = colors.state_layer(colors.surface, motion.tint, motion.depth);
            let on = colors
                .accent
                .blend(colors.accent_hover.opacity(motion.tint.clamp(0., 1.)))
                .blend(colors.accent_pressed.opacity(motion.depth.clamp(0., 1.)));

            (
                off.blend(on.opacity(amount)),
                colors.border_control.blend(on.opacity(amount)),
                colors
                    .border_control
                    .blend(colors.on_accent.opacity(amount)),
                colors.accent,
            )
        };
        let stretch = SPACE_S1 * (4. * amount * (1. - amount));
        let track = div()
            .flex()
            .items_center()
            .w(SWITCH_TRACK_WIDTH)
            .h(SWITCH_TRACK_HEIGHT)
            .px((SWITCH_TRACK_HEIGHT - SWITCH_THUMB_SIZE) / 2. - STROKE_CONTROL)
            .border(STROKE_CONTROL)
            .border_color(border)
            .bg(surface)
            .g2_stroke(Curve::Control, STROKE_CONTROL)
            .child(
                div()
                    .h(SWITCH_THUMB_SIZE)
                    .w(SWITCH_THUMB_SIZE + stretch)
                    .relative()
                    .left((SWITCH_TRACK_WIDTH - SWITCH_TRACK_HEIGHT) * amount - stretch * 0.5)
                    .bg(thumb)
                    .g2(Curve::Thumb)
                    .child(check_glyph(SWITCH_THUMB_SIZE, amount, false, mark)),
            );
        let track = div().relative().child(track).when(show_focus, |track| {
            track.child(focus_outline(colors.focus_ring).g2_stroke(Curve::Focus, STROKE_FOCUS))
        });

        Switch::new(self.id)
            .accessibility_label(self.label)
            .checked(self.checked)
            .disabled(self.disabled)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .when_else(
                cfg!(target_os = "android"),
                |switch| switch.size(CONTROL_ANDROID_MIN_TARGET_DP),
                |switch| switch.w(SWITCH_TRACK_WIDTH).h(ui_length(BUTTON_MEDIUM)),
            )
            .flex_shrink_0()
            .when(!self.disabled, |switch| switch.cursor_pointer())
            .child(sensor)
            .child(track)
            .on_change(move |next, _, window, cx| (self.on_change)(&next, window, cx))
    }
}

pub(super) fn focus_outline(color: Hsla) -> Div {
    div()
        .absolute()
        .inset(-(STROKE_FOCUS + STROKE_FOCUS_OFFSET))
        .rounded(RADIUS_NONE)
        .border(STROKE_FOCUS)
        .border_color(color)
}

pub fn progress(
    id: impl Into<ElementId>,
    label: &'static str,
    fraction: f32,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let id = id.into();

    let fraction = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };

    div()
        .id(id.clone())
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .aria_numeric_value(f64::from(fraction) * 100.)
        .h(LINEAR_TRACK_HEIGHT)
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(colors.surface_pressed)
        .child(progress_fill(id, fraction, colors.accent))
}

pub fn progress_fill(id: ElementId, fraction: f32, color: Hsla) -> impl IntoElement {
    ProgressFill {
        id,
        fraction,
        color,
    }
}

#[derive(IntoElement)]
struct ProgressFill {
    id: ElementId,
    fraction: f32,
    color: Hsla,
}

impl RenderOnce for ProgressFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            Cell::new(Transition::settled(self.fraction, now))
        });
        let state = state.read(cx);
        let transition = state.get().advance(self.fraction, now, cx.reduce_motion());

        state.set(transition);
        let (fraction, _) = transition.sample(now, window);
        let active = fraction > 0.02 && fraction < 0.995 && !cx.reduce_motion();
        let sheen_id = (self.id, "progress-sheen");

        div()
            .relative()
            .overflow_hidden()
            .h_full()
            .w(relative(fraction))
            .rounded_full()
            .bg(self.color)
            .when(active, |bar| {
                let clear = white().opacity(0.);
                let glow = white().opacity(0.24);
                bar.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(relative(0.42))
                        .flex()
                        .flex_row()
                        .child(div().w(relative(0.5)).h_full().bg(linear_gradient(
                            90.,
                            linear_color_stop(clear, 0.),
                            linear_color_stop(glow, 1.),
                        )))
                        .child(div().w(relative(0.5)).h_full().bg(linear_gradient(
                            90.,
                            linear_color_stop(glow, 0.),
                            linear_color_stop(clear, 1.),
                        )))
                        .with_animation(
                            sheen_id,
                            Animation::new(Duration::from_millis(1600)).repeat(),
                            |band, t| band.left(relative(-0.45 + 1.9 * t)),
                        ),
                )
            })
    }
}

// Animate each region once, never each bar or list item.
pub fn skeleton_pulse(id: &'static str, content: Div, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return content.into_any_element();
    }

    content
        .with_animation(
            id,
            Animation::new(Duration::from_millis(1500)).repeat(),
            |group, t| group.opacity(0.6 + 0.4 * super::spring_phase((2. * t - 1.).abs())),
        )
        .into_any_element()
}

pub fn loading_spinner(size: Pixels, cx: &App) -> impl IntoElement {
    Spinner::new()
        .icon(Icon::new(IconName::LoaderCircle))
        .with_size(size)
        .color(palette(cx).accent)
}

pub fn loading_indicator(id: &'static str, message: &'static str, cx: &App) -> impl IntoElement {
    let colors = palette(cx);

    TEXT_LABEL.apply(
        div()
            .id(id)
            .role(Role::Status)
            .flex()
            .items_center()
            .gap(SPACE_S3)
            .py(SPACE_S4)
            .text_color(colors.text_muted)
            .child(loading_spinner(ICON_LARGE, cx))
            .child(TEXT_LABEL.centered_label(div(), message, 1.0)),
    )
}

#[derive(Clone, Copy)]
pub enum StatusTone {
    Neutral,
    Active,
    Success,
    Warning,
    Danger,
}

impl StatusTone {
    pub fn marker(self) -> Option<IconName> {
        match self {
            Self::Success => Some(IconName::Check),
            Self::Warning => Some(IconName::TriangleAlert),
            Self::Danger => Some(IconName::CircleX),
            Self::Neutral | Self::Active => None,
        }
    }

    pub fn color(self, colors: Palette) -> Hsla {
        match self {
            Self::Neutral => colors.text_muted,
            Self::Active | Self::Success => colors.accent,
            Self::Warning => colors.warning,
            Self::Danger => colors.danger,
        }
    }
}

pub fn status_text(label: impl Into<SharedString>, tone: StatusTone, cx: &App) -> Div {
    TEXT_LABEL
        .apply(
            div()
                .text_color(tone.color(palette(cx)))
                .child(label.into()),
        )
        .when(matches!(tone, StatusTone::Active), |text| {
            text.font_weight(FontWeight::SEMIBOLD)
        })
}

pub fn status(label: impl Into<SharedString>, tone: StatusTone, cx: &App) -> Div {
    let label = label.into();
    let Some(marker) = tone.marker() else {
        return status_text(label, tone, cx);
    };

    TEXT_LABEL.apply(
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(SPACE_S1)
            .text_color(tone.color(palette(cx)))
            .child(
                control_glyph(marker, ICON_SMALL)
                    .with_size(ICON_SMALL)
                    .flex_shrink_0(),
            )
            .child(div().min_w_0().child(label)),
    )
}

pub fn tag(
    label: impl Into<SharedString>,
    glyph: Option<impl IntoElement>,
    parent_selected: bool,
    cx: &App,
) -> Div {
    let colors = palette(cx);
    let (background, foreground) = if parent_selected {
        (colors.accent_pressed, colors.on_accent)
    } else {
        (colors.surface_selected, colors.on_selected)
    };

    TEXT_CAPTION.apply(
        div()
            .flex()
            .items_center()
            .gap(SPACE_S1)
            .px(SPACE_S2)
            .bg(background)
            .g2(Curve::Chip)
            .text_color(foreground)
            .children(glyph)
            .child(label.into()),
    )
}

pub fn scrollable(
    id: impl Into<ElementId>,
    scroll: &ScrollHandle,
    content: impl IntoElement,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .min_h_0()
        .child(
            div()
                .id("scroll-viewport")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(content),
        )
        // GPUI measures every viewport child, including absolute elements.
        .child(Scrollbar::vertical(scroll).id("viewport-scrollbar"))
}

pub fn list_scrollbar(element: UniformList, scroll: &UniformListScrollHandle) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(element.track_scroll(scroll))
        .child(Scrollbar::vertical(scroll).id("list-scrollbar"))
}
