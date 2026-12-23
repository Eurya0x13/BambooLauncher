use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gpui_kit::base::Button as BaseButton;
use gpui_kit::base::{ElementExt as _, is_mobile};
use gpui_kit::component::{Icon, Sizable as _, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyTooltip, App, ClickEvent, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Window, accesskit::Toggled,
    canvas, div, point, transparent_black,
};

use super::motion::selection_amount;
use super::theme::palette;
use super::tokens::{
    BUTTON_MEDIUM, BUTTON_SMALL, CONTROL_DESKTOP_MIN_TARGET, FOOTER_ACTION_MIN_WIDTH, ICON_INLINE,
    ICON_LAUNCH, ICON_MEDIUM, ICON_SMALL, LIST_ACTION_PADDING, Palette, RADIUS_CONTROL,
    RADIUS_NONE, SHELL_SCALE, SHELL_TOPBAR_BUTTON, SHELL_TOPBAR_HEIGHT,
    SHELL_TOPBAR_ICON_TARGET_WIDTH, SPACE_S1, SPACE_S2, SPACE_S3, STROKE_CONTROL, STROKE_DIVIDER,
    STROKE_FOCUS, STROKE_FOCUS_OFFSET, STROKE_SELECTION, TEXT_H3, TEXT_LABEL, ui_length,
};
use super::{Continuous, Curve};
use gpui_kit::assets::IconName;

#[derive(Clone, Copy, Default)]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Outline,
    DangerOutline,
    Ghost,
    AccentGhost,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Default)]
pub enum ControlSize {
    Small,
    #[default]
    Medium,
}

impl ControlSize {
    pub(super) fn min_height(self) -> Pixels {
        match self {
            Self::Small => BUTTON_SMALL,
            Self::Medium => BUTTON_MEDIUM,
        }
    }
}

impl ButtonState {
    pub fn disabled_if(disabled: bool) -> Self {
        if disabled {
            Self::Disabled
        } else {
            Self::Ready
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonState {
    #[default]
    Ready,
    Loading,
    Disabled,
}

struct ButtonColors {
    background: Hsla,
    foreground: Hsla,
    border: Hsla,
    hover: Hsla,
    pressed: Hsla,
}

impl ButtonColors {
    fn resolve(variant: ButtonVariant, colors: Palette) -> Self {
        let transparent = transparent_black();
        match variant {
            ButtonVariant::Primary => Self {
                background: colors.accent,
                foreground: colors.on_accent,
                border: transparent,
                hover: colors.accent_hover,
                pressed: colors.accent_pressed,
            },
            ButtonVariant::Warning => Self {
                background: colors.warning_fill,
                foreground: colors.on_warning,
                border: colors.warning,
                hover: colors.warning_fill_hover,
                pressed: colors.warning_fill_pressed,
            },
            ButtonVariant::Danger => Self {
                background: colors.danger,
                foreground: colors.on_danger,
                border: transparent,
                hover: colors.danger_hover,
                pressed: colors.danger_pressed,
            },
            ButtonVariant::DangerOutline => Self {
                foreground: colors.danger,
                ..Self::resolve(ButtonVariant::Outline, colors)
            },
            ButtonVariant::AccentGhost => Self {
                foreground: colors.accent,
                ..Self::resolve(ButtonVariant::Ghost, colors)
            },
            ButtonVariant::Secondary | ButtonVariant::Outline | ButtonVariant::Ghost => {
                let (hover, pressed) = if cfg!(target_os = "android") {
                    (colors.surface_hover, colors.surface_pressed)
                } else {
                    (
                        colors.surface.blend(colors.accent.opacity(0.08)),
                        colors.surface.blend(colors.accent.opacity(0.12)),
                    )
                };

                Self {
                    background: match variant {
                        ButtonVariant::Secondary => colors.surface,
                        _ => transparent,
                    },
                    foreground: colors.text,
                    border: match variant {
                        ButtonVariant::Ghost => transparent,
                        _ => colors.border_control,
                    },
                    hover,
                    pressed,
                }
            }
        }
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

enum ButtonContent {
    Animated {
        duration: std::time::Duration,
        paint: Box<dyn FnOnce(super::press::ButtonMotion) -> AnyElement>,
    },
    Text,
    Icon(IconName),
    Labeled {
        glyph: AnyElement,
        glyph_width: Pixels,
    },
    Custom(AnyElement),
}

#[derive(Clone, Copy)]
enum SelectionStyle {
    Outline,
    Row,
    Content,
}

/// Small controls use an optical weight of their own. Keep a stable SVG path so
/// GPUI can reuse its rasterized mask across rows, colors and repaints.
pub fn control_glyph(name: IconName, size: Pixels) -> Icon {
    if size > gpui_kit::px(20.) {
        return Icon::new(name);
    }

    thread_local! {
        static PATHS: RefCell<HashMap<IconName, SharedString>> = RefCell::default();
    }
    let path = PATHS.with_borrow_mut(|paths| {
        paths
            .entry(name)
            .or_insert_with(|| format!("bamboo-small/{}", name.path()).into())
            .clone()
    });
    Icon::default().path(path)
}

pub fn icon(name: IconName) -> impl IntoElement {
    scaled_icon(name, 1.0)
}

pub fn scaled_icon(name: IconName, scale: f32) -> impl IntoElement {
    sized_icon(name, ICON_MEDIUM * scale)
}

pub fn sized_icon(name: IconName, size: Pixels) -> impl IntoElement {
    control_glyph(name, size).size(ui_length(size))
}

pub fn inline_icon(name: IconName) -> impl IntoElement {
    sized_icon(name, ICON_INLINE)
}

pub fn play_icon() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, (), window, _| {
            // Use the filled triangle from the browser preview's 18 px icon.
            let at = |x: f32, y: f32| {
                bounds.origin
                    + point(
                        bounds.size.width * (x / 18.),
                        bounds.size.height * (y / 18.),
                    )
            };
            let mut triangle = PathBuilder::fill();
            triangle.move_to(at(6., 3.4));
            triangle.line_to(at(14.5, 9.));
            triangle.line_to(at(6., 14.6));
            triangle.close();

            if let Ok(path) = triangle.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .size(ui_length(ICON_LAUNCH))
    .flex_shrink_0()
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    content: ButtonContent,
    focus: Option<FocusHandle>,
    selection: Option<(bool, SelectionStyle)>,
    selection_panel: Option<Hsla>,
    full_width: bool,
    minimum_width: Pixels,
    padding: Option<(Pixels, Pixels)>,
    layout_scale: f32,
    fill_height: Option<Pixels>,
    surface_opacity: f32,
    compact_topbar: bool,
    tile: bool,
    variant: ButtonVariant,
    size: ControlSize,
    state: ButtonState,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::from_parts(id.into(), label.into(), ButtonContent::Text)
    }

    // Keep the shared initializer independent of the caller's ID, label and element types.
    fn from_parts(id: ElementId, label: SharedString, content: ButtonContent) -> Self {
        Self {
            id,
            label,
            content,
            focus: None,
            selection: None,
            selection_panel: None,
            full_width: false,
            minimum_width: CONTROL_DESKTOP_MIN_TARGET,
            padding: None,
            layout_scale: 1.0,
            fill_height: None,
            surface_opacity: 1.0,
            compact_topbar: false,
            tile: false,
            variant: ButtonVariant::default(),
            size: ControlSize::default(),
            state: ButtonState::default(),
            on_click: None,
        }
    }

    pub fn icon_only(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: IconName,
    ) -> Self {
        Self::from_parts(id.into(), label.into(), ButtonContent::Icon(icon))
    }

    pub fn topbar_icon(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: IconName,
    ) -> Self {
        Self::icon_only(id, label, icon).topbar()
    }

    pub fn topbar(mut self) -> Self {
        self.compact_topbar = cfg!(target_os = "android");
        self.layout_scale(SHELL_SCALE)
            .variant(ButtonVariant::Outline)
    }

    pub fn with_content(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        content: impl IntoElement,
    ) -> Self {
        Self::from_parts(
            id.into(),
            label.into(),
            ButtonContent::Custom(content.into_any_element()),
        )
    }

    /// The child owns all visual feedback. The button owns the fixed hit area,
    /// focus, accessibility and action, even while the child is moving.
    pub fn animated<E: IntoElement>(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        millis: u64,
        paint: impl FnOnce(super::press::ButtonMotion) -> E + 'static,
    ) -> Self {
        let content = ButtonContent::Animated {
            duration: std::time::Duration::from_millis(millis),
            paint: Box::new(move |motion| paint(motion).into_any_element()),
        };

        Self::from_parts(id.into(), label.into(), content)
            .tile()
            .padding(gpui_kit::px(0.), gpui_kit::px(0.))
            .variant(ButtonVariant::Ghost)
    }

    pub fn labeled_icon(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: IconName,
    ) -> Self {
        Self::labeled_icon_scaled(id, label, glyph, 1.0)
    }

    pub fn labeled_icon_scaled(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: IconName,
        scale: f32,
    ) -> Self {
        let width = ICON_INLINE * scale;

        Self::labeled_glyph(
            id,
            label,
            control_glyph(glyph, width).size(ui_length(width)),
            width,
        )
        .layout_scale(scale)
    }

    pub fn labeled_glyph(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: impl IntoElement,
        glyph_width: Pixels,
    ) -> Self {
        Self::from_parts(
            id.into(),
            label.into(),
            ButtonContent::Labeled {
                glyph: glyph.into_any_element(),
                glyph_width,
            },
        )
    }

    pub fn layout_scale(mut self, scale: f32) -> Self {
        self.layout_scale = scale;
        self
    }

    pub fn forward_link(id: &'static str, label: &'static str) -> Self {
        let content = div()
            .flex()
            .items_center()
            .gap(SPACE_S2)
            .child(TEXT_LABEL.centered_label(div(), label, 1.0))
            .child(inline_icon(IconName::ArrowRight));

        Self::with_content(id, label, content)
            .tile()
            .size(ControlSize::Small)
            .variant(ButtonVariant::AccentGhost)
    }

    pub fn back(id: &'static str, destination: &'static str) -> Self {
        let label = tr_format!("返回{}", destination);
        let content = div()
            .flex()
            .items_center()
            .gap(SPACE_S2)
            .child(icon(IconName::ArrowLeft))
            .child(TEXT_H3.apply(div().whitespace_nowrap().child(destination)));

        Self::with_content(id, label, content)
            .tile()
            .padding(Pixels::ZERO, SPACE_S1)
            .variant(ButtonVariant::AccentGhost)
    }

    pub fn footer_action(self) -> Self {
        self.tile()
            .size(ControlSize::Medium)
            .min_width(FOOTER_ACTION_MIN_WIDTH)
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selection = Some((selected, SelectionStyle::Outline));
        self
    }

    pub fn selected_on_panel(mut self, selected: bool, panel: Hsla) -> Self {
        self.selection_panel = Some(panel);
        self.selected(selected)
    }

    pub fn selected_in_content(mut self, selected: bool) -> Self {
        self.selection = Some((selected, SelectionStyle::Content));
        self
    }

    pub fn selected_row(mut self, selected: bool) -> Self {
        self.selection = Some((selected, SelectionStyle::Row));
        self
    }

    pub fn padding(mut self, horizontal: Pixels, vertical: Pixels) -> Self {
        self.padding = Some((horizontal, vertical));
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn surface_opacity(mut self, opacity: f32) -> Self {
        self.surface_opacity = opacity;
        self
    }

    pub fn min_width(mut self, width: Pixels) -> Self {
        self.minimum_width = width.max(CONTROL_DESKTOP_MIN_TARGET);
        self
    }

    pub fn fill_height(mut self, minimum: Pixels) -> Self {
        self.fill_height = Some(minimum);
        self
    }

    pub fn tile(mut self) -> Self {
        self.tile = true;
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn state(mut self, state: ButtonState) -> Self {
        self.state = state;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let style = ButtonColors::resolve(self.variant, colors);
        let focus = self.focus.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let show_focus = focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let ready = self.state == ButtonState::Ready;
        let loading = self.state == ButtonState::Loading;

        let duration = match &self.content {
            ButtonContent::Animated { duration, .. } => *duration,
            _ => std::time::Duration::ZERO,
        };
        let custom = !duration.is_zero();
        // Quiet inline actions and list rows stay still while pressed.
        let flush = self.tile
            && matches!(
                self.variant,
                ButtonVariant::Ghost | ButtonVariant::AccentGhost
            );
        let curved = !custom
            && !flush
            && !self.compact_topbar
            && matches!(self.selection, None | Some((_, SelectionStyle::Outline)));
        let duration = if curved {
            super::tokens::MOTION_FAST
        } else {
            duration
        };
        let reduce = cx.reduce_motion();
        let (motion, observer) = if ready && (!reduce || custom || curved) {
            let (sample, listener) =
                super::press::feedback(self.id.clone(), duration, reduce, window, cx);
            (sample, Some(listener))
        } else {
            (Default::default(), None)
        };
        let depth = if custom { 0. } else { motion.depth };

        let compression = depth.max(0.);
        let ring_outset = STROKE_FOCUS + STROKE_FOCUS_OFFSET;
        let row = matches!(self.selection, Some((_, SelectionStyle::Row)));
        let content_selection = matches!(self.selection, Some((_, SelectionStyle::Content)));
        let selected_row = matches!(self.selection, Some((true, SelectionStyle::Row)));
        let selected = self.selection.is_some_and(|(selected, _)| selected);

        let selection = if let Some((selected, _)) = self.selection
            && !content_selection
        {
            selection_amount(self.id.clone(), selected, window, cx)
        } else {
            0.
        };

        let selectable = self.selection.is_some() && !content_selection;
        let selection_color = self
            .selection_panel
            .map_or(colors.surface_selected, |panel| {
                super::theme::panel_selection_fill(panel, colors)
            });

        let selection_background = |amount| {
            let fill = selection_color.opacity(amount);

            if style.background.a == 0.0 {
                fill
            } else {
                style.background.blend(fill)
            }
            .opacity(self.surface_opacity)
        };

        // Lists share a continuous surface. Keep the baseline, separators and
        // selection rail stationary even while the press spring settles.
        let list_row =
            row || (self.full_width && self.tile && matches!(self.variant, ButtonVariant::Ghost));
        let row_press = list_row && compression > 0.;

        let selected_background = if row_press {
            let base = selection_background(selection);
            if selection > 0. {
                base.blend(
                    colors
                        .accent
                        .opacity(0.12 * compression * self.surface_opacity),
                )
            } else {
                style.pressed.opacity(compression * self.surface_opacity)
            }
        } else {
            selection_background(selection)
        };

        let preview = |state: StyleRefinement| {
            state
                .bg(selection_background(1.))
                .text_color(colors.on_selected)
        };
        let icon_only = matches!(self.content, ButtonContent::Icon(_));
        let compact_topbar = self.compact_topbar;
        let scale = self.layout_scale;

        let min_height = if compact_topbar {
            SHELL_TOPBAR_HEIGHT - STROKE_DIVIDER
        } else {
            self.size.min_height() * scale
        };

        let target = min_height.max(CONTROL_DESKTOP_MIN_TARGET * scale);
        let padding = self.padding.unwrap_or(if row {
            (LIST_ACTION_PADDING, LIST_ACTION_PADDING)
        } else {
            (SPACE_S3, SPACE_S1)
        });

        let radius = if compact_topbar || custom {
            RADIUS_NONE
        } else {
            RADIUS_CONTROL
        };

        let glyph_scale = scale * (1. - 0.08 * depth);
        let content = match self.content {
            ButtonContent::Text => TEXT_LABEL
                .centered_label(div().min_w_0().text_center(), self.label.clone(), scale)
                .into_any_element(),
            ButtonContent::Icon(name) if compact_topbar => {
                control_glyph(name, ICON_SMALL * glyph_scale)
                    .with_size(ICON_SMALL * glyph_scale)
                    .into_any_element()
            }
            ButtonContent::Icon(name) => scaled_icon(name, glyph_scale).into_any_element(),
            ButtonContent::Labeled { glyph, glyph_width } => div()
                .flex()
                .items_center()
                .gap(SPACE_S2 * scale)
                .child(
                    div()
                        .w(ui_length(glyph_width))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph),
                )
                .child(TEXT_LABEL.centered_label(
                    div().min_w_0().text_center(),
                    self.label.clone(),
                    scale,
                ))
                .when(!self.full_width, |content| {
                    content.child(div().w(SPACE_S2 * scale).flex_shrink_0())
                })
                .into_any_element(),
            ButtonContent::Custom(content) => content,
            ButtonContent::Animated { paint, .. } => paint(motion),
        };

        let content = if compact_topbar {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(SHELL_TOPBAR_BUTTON - SPACE_S1 * depth)
                .when(icon_only, |face| {
                    face.w(SHELL_TOPBAR_BUTTON - SPACE_S1 * depth)
                })
                .when(!icon_only, |face| face.px(SPACE_S2 * scale))
                .border(STROKE_CONTROL)
                .border_color(if selected {
                    colors.accent
                } else {
                    style.border
                })
                .bg(if selection > 0. {
                    selection_color
                        .opacity(selection)
                        .blend(style.pressed.opacity(compression))
                } else {
                    style.pressed.opacity(compression)
                })
                .when(ready && selectable, |face| {
                    face.when(show_focus, |face| {
                        face.bg(selection_background(1.))
                            .text_color(colors.on_selected)
                    })
                    .group_hover("compact-choice", preview)
                })
                .child(content)
                .into_any_element()
        } else {
            content
        };

        let inset_face = curved || (depth != 0. && !compact_topbar && !list_row);

        let painted = |color| {
            if inset_face {
                transparent_black()
            } else {
                color
            }
        };

        let button = BaseButton::new(self.id.clone())
            .track_focus(&focus)
            .when(compact_topbar && selectable, |button| {
                button.group("compact-choice")
            })
            .accessibility_label(self.label.clone())
            .disabled(!ready)
            .relative()
            .min_w(ui_length(self.minimum_width * scale))
            .when_else(
                compact_topbar,
                |button| button.min_h(min_height),
                |button| button.min_h(ui_length(min_height)),
            )
            .when_some(self.fill_height, |button, minimum| {
                button
                    .flex_grow(1.)
                    .min_h(ui_length((minimum * scale).max(min_height)))
            })
            .when(icon_only && !compact_topbar, |button| {
                button.size(ui_length(target))
            })
            .when(icon_only && compact_topbar, |button| {
                button.w(SHELL_TOPBAR_ICON_TARGET_WIDTH)
            })
            .when(!icon_only && !compact_topbar, |button| {
                button
                    .px(ui_length(padding.0 * scale))
                    .py(ui_length(padding.1 * scale))
            })
            .rounded(radius)
            .when(
                !row && !compact_topbar && !content_selection && !custom,
                |button| button.border(STROKE_CONTROL),
            )
            .bg(if compact_topbar {
                style.background
            } else {
                painted(selected_background)
            })
            .border_color(painted(style.border))
            .text_color(style.foreground)
            .when(self.full_width && !icon_only, |button| {
                button.w_full().justify_start()
            })
            .when_some(self.selection, |button, (selected, _)| {
                button
                    .when(!content_selection, |button| button.selected(selected))
                    .aria_toggled(if selected {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
            })
            .styles(|styles| {
                styles
                    .selected(|selected| {
                        selected
                            .when(!compact_topbar, |style| {
                                style.bg(painted(selected_background))
                            })
                            .text_color(colors.on_selected)
                            .when(!row, |style| style.border_color(painted(colors.accent)))
                    })
                    .disabled(|disabled| {
                        disabled.when(!loading, |disabled| {
                            disabled
                                .bg(painted(
                                    colors.surface_disabled.opacity(self.surface_opacity),
                                ))
                                .text_color(colors.text_disabled)
                                .border_color(transparent_black())
                        })
                    })
            })
            .when(ready, |button| button.cursor_pointer())
            .when(
                cfg!(target_os = "android")
                    && ready
                    && selectable
                    && !compact_topbar
                    && !inset_face
                    && !row_press,
                |button| button.hover(preview).focus_visible(preview),
            )
            .when(
                ready && !inset_face && !custom && (!selected || content_selection),
                |button| {
                    let feedback = |style: StyleRefinement, background: Hsla| {
                        let style = style.bg(background.opacity(self.surface_opacity));
                        if !cfg!(target_os = "android")
                            && matches!(self.variant, ButtonVariant::AccentGhost)
                        {
                            style.text_color(colors.on_selected)
                        } else {
                            style
                        }
                    };

                    button
                        .when(
                            self.selection.is_none()
                                || (cfg!(target_os = "android") && content_selection),
                            |button| {
                                let hover = if row_press {
                                    style.hover.blend(style.pressed.opacity(compression))
                                } else {
                                    style.hover
                                };

                                button.hover(|state| feedback(state, hover))
                            },
                        )
                        .when(!list_row || cx.reduce_motion(), |button| {
                            button.active(|state| feedback(state, style.pressed))
                        })
                },
            )
            .when(loading, |button| button.aria_description(tr!("正在处理")))
            .when_some(self.on_click, |button, handler| button.on_click(handler))
            .children(observer)
            .when(inset_face, |button| {
                // Keep the base button and its text at their measured size. Only
                // inset the paint layer, so adjacent controls never move.
                let bordered = !row && !content_selection;
                let stroke = if bordered {
                    STROKE_CONTROL
                } else {
                    Pixels::ZERO
                };

                let x = SPACE_S1 * (if icon_only { 0.45 } else { 0.75 } * depth) - stroke;
                let y = SPACE_S1 * 0.4 * depth - stroke;

                let fill = if curved && !ready && !loading {
                    colors.surface_disabled.opacity(self.surface_opacity)
                } else if curved && selection > 0. {
                    let state = colors.accent.opacity(0.08 * motion.tint.clamp(0., 1.));
                    selected_background
                        .blend(state)
                        .blend(colors.accent.opacity(0.12 * compression))
                } else if curved {
                    let amount = motion.tint.clamp(0., 1.);
                    let over = if style.background.a == 0. {
                        style.hover.opacity(amount)
                    } else {
                        style.background.blend(style.hover.opacity(amount))
                    };
                    over.blend(style.pressed.opacity(compression))
                        .opacity(self.surface_opacity)
                } else if selected && !content_selection {
                    selected_background.blend(colors.accent.opacity(0.12 * compression))
                } else if selected_background.a == 0. {
                    style.pressed.opacity(self.surface_opacity * compression)
                } else {
                    style
                        .background
                        .blend(style.pressed.opacity(compression))
                        .opacity(self.surface_opacity)
                };

                button.opacity(1. - 0.12 * compression).child(
                    div()
                        .absolute()
                        .left(x)
                        .right(x)
                        .top(y)
                        .bottom(y)
                        .rounded(radius)
                        .border(stroke)
                        .border_color(if curved && !ready && !loading {
                            transparent_black()
                        } else if selected && bordered {
                            colors.accent
                        } else {
                            style.border
                        })
                        .bg(fill)
                        .when(curved, |face| face.g2(Curve::Control)),
                )
            })
            .child(content)
            .when(selected_row, |button| {
                button.child(
                    div()
                        .absolute()
                        .left(STROKE_SELECTION)
                        .top(gpui_kit::relative(0.5 - 0.2 * selection))
                        .bottom(gpui_kit::relative(0.5 - 0.2 * selection))
                        .w(STROKE_SELECTION)
                        .rounded_full()
                        .bg(colors.accent),
                )
            })
            .when(show_focus, |button| {
                button.child(
                    div()
                        .absolute()
                        .inset(if compact_topbar {
                            SPACE_S1
                        } else {
                            -ring_outset
                        })
                        .rounded(if radius == RADIUS_NONE {
                            radius
                        } else {
                            radius + ring_outset
                        })
                        .border(STROKE_FOCUS)
                        .border_color(colors.focus_ring)
                        .when(curved, |ring| ring.g2_stroke(Curve::Focus, STROKE_FOCUS)),
                )
            });

        let button = if icon_only && ready && !is_mobile() {
            icon_tooltip(button, self.id, self.label, focus, window, cx)
        } else {
            button
        };

        TEXT_LABEL.apply_scaled(button, scale)
    }
}

fn icon_tooltip(
    button: BaseButton,
    id: ElementId,
    label: SharedString,
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> BaseButton {
    let dismissed = window
        .with_element_namespace(id, |window| {
            window.use_keyed_state("icon-tooltip-dismissed", cx, |_, _| {
                Rc::new(Cell::new(false))
            })
        })
        .read(cx)
        .clone();

    let hover_label = label.clone();
    let button = button
        .hoverable_tooltip(move |window, cx| Tooltip::new(hover_label.clone()).build(window, cx));

    if !focus.is_focused(window) || !window.last_input_was_keyboard() {
        dismissed.set(false);
        return button;
    }

    if dismissed.get() {
        return button;
    }

    button
        .on_prepaint(move |bounds, window, cx| {
            if window.is_window_active() && window.content_mask().bounds.contains(&bounds.center())
            {
                let view = Tooltip::new(label).build(window, cx);
                window.set_tooltip(AnyTooltip {
                    view,
                    mouse_position: point(bounds.left(), bounds.bottom() + SPACE_S1),
                    check_visible_and_update: Rc::new(move |_, window, _| {
                        focus.is_focused(window) && window.last_input_was_keyboard()
                    }),
                });
            }
        })
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                dismissed.set(true);
                window.refresh();
                cx.stop_propagation();
            }
        })
}
