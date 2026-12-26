use std::{cell::Cell, rc::Rc};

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
    BUTTON_DESKTOP_PADDING, BUTTON_MEDIUM, BUTTON_MIN_WIDTH_MEDIUM, BUTTON_MIN_WIDTH_SMALL,
    BUTTON_SMALL, CONTROL_DESKTOP_MIN_TARGET, FOOTER_ACTION_MIN_WIDTH, ICON_INLINE, ICON_LAUNCH,
    ICON_MEDIUM, ICON_SMALL, LIST_ACTION_PADDING, Palette, RADIUS_CONTROL, RADIUS_NONE,
    SHELL_TOPBAR_BUTTON, SHELL_TOPBAR_HEIGHT, SHELL_TOPBAR_ICON_TARGET_WIDTH, SPACE_S0, SPACE_S1,
    SPACE_S2, SPACE_S3, STROKE_CONTROL, STROKE_DIVIDER, STROKE_FOCUS, STROKE_FOCUS_OFFSET,
    STROKE_SELECTION, TEXT_ACTION, TEXT_H3, TEXT_LABEL, ui_length,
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
                hover: colors.accent_hover,
                pressed: colors.accent_pressed,
            },
            ButtonVariant::Warning => Self {
                background: colors.warning_fill,
                foreground: colors.on_warning,
                hover: colors.warning_fill_hover,
                pressed: colors.warning_fill_pressed,
            },
            ButtonVariant::Danger => Self {
                background: colors.danger,
                foreground: colors.on_danger,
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
            ButtonVariant::Secondary | ButtonVariant::Outline | ButtonVariant::Ghost => Self {
                background: match variant {
                    ButtonVariant::Ghost => transparent,
                    _ => colors.control_surface(),
                },
                foreground: colors.text,
                hover: colors.surface_hover,
                pressed: colors.surface_pressed,
            },
        }
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

enum LabelGlyph {
    Fixed(AnyElement),
    Action(IconName),
}

enum ButtonContent {
    Animated {
        duration: std::time::Duration,
        paint: Box<dyn FnOnce(super::press::ButtonMotion) -> AnyElement>,
    },
    Text,
    Icon(IconName),
    Labeled {
        glyph: LabelGlyph,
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

pub const ICON_HOVER_MS: u64 = 550;
pub const ICON_HOVER_DEGREES: f32 = -16.;

/// Match the theme switch while keeping both the hit box and the icon's layout fixed.
pub fn animated_icon(
    name: IconName,
    side: Pixels,
    motion: super::press::ButtonMotion,
) -> AnyElement {
    if !cfg!(target_os = "android") && matches!(name, IconName::Ellipsis | IconName::Play) {
        return super::action_glyph(name, ui_length(side), motion);
    }

    let glyph = control_glyph(name, side);
    if cfg!(target_os = "android") || (motion.icon_hover == 0. && motion.icon_depth == 0.) {
        return glyph.into_any_element();
    }

    let angle = (ICON_HOVER_DEGREES * motion.icon_hover).to_radians();
    let scale = motion.icon_scale();
    let transform = gpui_kit::Transformation::rotate(gpui_kit::radians(angle))
        .with_scaling(gpui_kit::size(scale, scale));

    div()
        .relative()
        .top(gpui_kit::px(motion.icon_depth))
        .child(glyph.transform(transform))
        .into_any_element()
}

/// Keep the original SVG stroke and view box at every control size.
pub fn control_glyph(name: IconName, size: Pixels) -> Icon {
    Icon::new(name).size(ui_length(size))
}

pub fn icon(name: IconName) -> impl IntoElement {
    scaled_icon(name, 1.0)
}

pub fn scaled_icon(name: IconName, scale: f32) -> impl IntoElement {
    sized_icon(name, ICON_MEDIUM * scale)
}

pub fn sized_icon(name: IconName, size: Pixels) -> impl IntoElement {
    control_glyph(name, size)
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

#[derive(Clone, Copy)]
enum FocusFace {
    Outside(Curve),
    Inside { curve: Curve, top: Pixels },
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    content: ButtonContent,
    focus: Option<FocusHandle>,
    focus_face: Option<FocusFace>,
    selection: Option<(bool, SelectionStyle)>,
    selection_panel: Option<Hsla>,
    full_width: bool,
    minimum_width: Option<Pixels>,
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
            focus_face: None,
            selection: None,
            selection_panel: None,
            full_width: false,
            minimum_width: None,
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
        self.variant(ButtonVariant::Outline)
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
            .padding(SPACE_S0, SPACE_S0)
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

        if !cfg!(target_os = "android") && matches!(glyph, IconName::Download | IconName::Plus) {
            let content = ButtonContent::Labeled {
                glyph: LabelGlyph::Action(glyph),
                glyph_width: width,
            };
            return Self::from_parts(id.into(), label.into(), content).layout_scale(scale);
        }

        Self::labeled_glyph(id, label, control_glyph(glyph, width), width).layout_scale(scale)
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
                glyph: LabelGlyph::Fixed(glyph.into_any_element()),
                glyph_width,
            },
        )
    }

    pub fn layout_scale(mut self, scale: f32) -> Self {
        self.layout_scale = scale;
        self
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

    /// Match the focus ring to the curve painted by an animated child.
    pub fn focus_curve(mut self, face: Curve) -> Self {
        self.focus_face = Some(FocusFace::Outside(face));
        self
    }

    /// Keep the focus ring inside the hit area, for rows in a clipped list.
    pub fn focus_inside(self, face: Curve) -> Self {
        self.focus_inside_from(face, Pixels::ZERO)
    }

    /// A tile can extend its hit target above the colored face for raised artwork.
    pub fn focus_inside_from(mut self, curve: Curve, top: Pixels) -> Self {
        self.focus_face = Some(FocusFace::Inside { curve, top });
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
        self.minimum_width = Some(width.max(CONTROL_DESKTOP_MIN_TARGET));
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
        let row = matches!(self.selection, Some((_, SelectionStyle::Row)));
        let content_selection = matches!(self.selection, Some((_, SelectionStyle::Content)));
        // Android also paints touch feedback behind content that shows its own selection.
        let curved =
            !custom && !self.compact_topbar && (cfg!(target_os = "android") || !content_selection);
        // Lists share a continuous surface. Keep the baseline, separators and
        // selection rail stationary even while the press spring settles.
        let list_row =
            row || (self.full_width && self.tile && matches!(self.variant, ButtonVariant::Ghost));
        let still = if cfg!(target_os = "android") {
            list_row
        } else {
            flush || row
        };
        let icon_only = matches!(self.content, ButtonContent::Icon(_));
        let desktop_icon = icon_only && !cfg!(target_os = "android");
        let action = matches!(
            self.content,
            ButtonContent::Labeled {
                glyph: LabelGlyph::Action(_),
                ..
            }
        );
        let duration = if desktop_icon || action {
            std::time::Duration::from_millis(ICON_HOVER_MS)
        } else if curved {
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
        let depth = if custom || desktop_icon || (action && reduce) || (curved && still) {
            0.
        } else {
            motion.depth
        };

        let compression = if custom { 0. } else { motion.depth.max(0.) };
        let ring_outset = STROKE_FOCUS + STROKE_FOCUS_OFFSET;
        let (ring_curve, ring_inset, ring_top) = match self.focus_face {
            Some(FocusFace::Inside { curve, top }) => (Some(curve), Pixels::ZERO, top),
            Some(FocusFace::Outside(face)) => (Some(face.focus_ring()), -ring_outset, -ring_outset),
            None if self.compact_topbar => (None, SPACE_S1, SPACE_S1),
            None => {
                let continuous = curved || cfg!(target_os = "android");
                (
                    continuous.then_some(Curve::Focus),
                    -ring_outset,
                    -ring_outset,
                )
            }
        };

        // The animated face paints its own fill, so its label follows the same tint.
        let accent_icon = desktop_icon
            && matches!(
                self.variant,
                ButtonVariant::Ghost | ButtonVariant::Outline | ButtonVariant::Secondary
            );
        let foreground = if accent_icon {
            style.foreground.blend(colors.accent.opacity(motion.hover))
        } else if curved
            && !cfg!(target_os = "android")
            && matches!(self.variant, ButtonVariant::AccentGhost)
        {
            let amount = motion.tint.max(motion.depth).clamp(0., 1.);
            style.foreground.blend(colors.on_selected.opacity(amount))
        } else {
            style.foreground
        };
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

        let row_press = list_row && compression > 0.;
        let touch_row = cfg!(target_os = "android") && row;
        // Hover and keyboard focus preview the selection of an Android row.
        let shown = if touch_row && ready && !row_press {
            selection.max(motion.hover).max(f32::from(show_focus))
        } else {
            selection
        };
        let foreground = if touch_row {
            foreground.blend(colors.on_selected.opacity(shown))
        } else {
            foreground
        };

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
            selection_background(shown)
        };

        let preview = |state: StyleRefinement| {
            state
                .bg(selection_background(1.))
                .text_color(colors.on_selected)
        };
        let compact_topbar = self.compact_topbar;
        let scale = self.layout_scale;
        let min_height = if compact_topbar {
            SHELL_TOPBAR_HEIGHT - STROKE_DIVIDER
        } else {
            self.size.min_height() * scale
        };

        // Keep explicit widths, inline actions, and custom artwork in their own grids.
        let minimum_width = self.minimum_width.unwrap_or_else(|| {
            if !cfg!(target_os = "android")
                && curved
                && !row
                && !self.full_width
                && matches!(
                    self.content,
                    ButtonContent::Text | ButtonContent::Labeled { .. }
                )
                && !matches!(
                    self.variant,
                    ButtonVariant::Ghost | ButtonVariant::AccentGhost
                )
            {
                match self.size {
                    ControlSize::Small => BUTTON_MIN_WIDTH_SMALL,
                    ControlSize::Medium => BUTTON_MIN_WIDTH_MEDIUM,
                }
            } else {
                CONTROL_DESKTOP_MIN_TARGET
            }
        });
        let target = min_height.max(CONTROL_DESKTOP_MIN_TARGET * scale);
        let regular = matches!(self.size, ControlSize::Medium)
            && !row
            && !flush
            && !self.full_width
            && self.padding.is_none();
        let label_style = if regular { TEXT_ACTION } else { TEXT_LABEL };
        let padding = self.padding.unwrap_or(if row {
            (LIST_ACTION_PADDING, LIST_ACTION_PADDING)
        } else if regular {
            (BUTTON_DESKTOP_PADDING, SPACE_S1)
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
            ButtonContent::Text => label_style
                .centered_label(div().min_w_0().text_center(), self.label.clone(), scale)
                .into_any_element(),
            ButtonContent::Icon(name) if compact_topbar => {
                control_glyph(name, ICON_SMALL * glyph_scale)
                    .with_size(ICON_SMALL * glyph_scale)
                    .into_any_element()
            }
            ButtonContent::Icon(name) if desktop_icon => {
                animated_icon(name, ICON_MEDIUM * scale, motion)
            }
            ButtonContent::Icon(name) => scaled_icon(name, glyph_scale).into_any_element(),
            ButtonContent::Labeled { glyph, glyph_width } => div()
                .flex()
                .items_center()
                .when_else(
                    regular,
                    |el| el.gap(ui_length(SPACE_S2 * scale)),
                    |el| el.gap(SPACE_S2 * scale),
                )
                .child(
                    div()
                        .w(ui_length(glyph_width))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match glyph {
                            LabelGlyph::Fixed(element) => element,
                            LabelGlyph::Action(name) => {
                                super::action_glyph(name, ui_length(glyph_width), motion)
                            }
                        }),
                )
                .child(label_style.centered_label(
                    div().min_w_0().text_center(),
                    self.label.clone(),
                    scale,
                ))
                .when(!self.full_width && !regular, |content| {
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
                .border_color(transparent_black())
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
            if inset_face || custom {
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
            .min_w(ui_length(minimum_width * scale))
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
                button
                    .size(ui_length(target))
                    .when(!cfg!(target_os = "android"), |button| {
                        button.flex_shrink_0()
                    })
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
                !regular && !row && !compact_topbar && !content_selection && !custom,
                |button| button.border(STROKE_CONTROL),
            )
            .bg(if compact_topbar {
                style.background
            } else {
                painted(selected_background)
            })
            .border_color(transparent_black())
            .text_color(foreground)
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
                        .when(self.selection.is_none(), |button| {
                            let hover = if row_press {
                                style.hover.blend(style.pressed.opacity(compression))
                            } else {
                                style.hover
                            };

                            button.hover(|state| feedback(state, hover))
                        })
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
                let bordered = !regular && !row && !content_selection;
                let stroke = if bordered {
                    STROKE_CONTROL
                } else {
                    Pixels::ZERO
                };

                let x = SPACE_S1 * (if icon_only { 0.45 } else { 0.75 } * depth) - stroke;
                let y = SPACE_S1 * 0.4 * depth - stroke;

                let fill = if curved && !ready && !loading {
                    colors.surface_disabled.opacity(self.surface_opacity)
                } else if curved && row {
                    selected_background
                } else if curved && selection > 0. {
                    let state = colors.accent.opacity(0.08 * motion.tint.clamp(0., 1.));
                    selected_background
                        .blend(state)
                        .blend(colors.accent.opacity(0.12 * compression))
                } else if curved {
                    let amount = if accent_icon {
                        motion.hover
                    } else {
                        motion.tint
                    };
                    let hover = style.hover.opacity(amount);
                    let over = if style.background.a == 0. {
                        hover
                    } else {
                        style.background.blend(hover)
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

                button.opacity(1. - 0.12 * depth.max(0.)).child(
                    div()
                        .absolute()
                        .left(x)
                        .right(x)
                        .top(y)
                        .bottom(y)
                        .rounded(radius)
                        .border(stroke)
                        .border_color(transparent_black())
                        .bg(fill)
                        .when(curved, |face| face.g2_stroke(Curve::Control, stroke)),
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
                        .inset(ring_inset)
                        .top(ring_top)
                        .rounded(if radius == RADIUS_NONE {
                            radius
                        } else {
                            radius + ring_outset
                        })
                        .border(STROKE_FOCUS)
                        .border_color(colors.focus_ring)
                        .when_some(ring_curve, |ring, curve| {
                            ring.g2_stroke(curve, STROKE_FOCUS)
                        }),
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

#[derive(Clone, Copy)]
enum DismissedHint {
    Click(gpui_kit::Point<Pixels>),
    UntilFocusLeaves,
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
                Rc::new(Cell::new(None))
            })
        })
        .read(cx)
        .clone();

    // Dropping the tooltip builder cancels GPUI's pending hover timer. Keep it
    // disarmed while the pointer is stationary under a newly opened dialog.
    let pressed = dismissed.clone();
    let button = button.on_mouse_down(gpui_kit::MouseButton::Left, move |event, _, _| {
        pressed.set(Some(DismissedHint::Click(event.position)));
    });
    let keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
    match dismissed.get() {
        Some(DismissedHint::Click(at)) if at == window.mouse_position() => {
            // Restoring the trigger's focus on Escape must not consume another Escape.
            if keyboard {
                dismissed.set(Some(DismissedHint::UntilFocusLeaves));
            }
            return button;
        }
        Some(DismissedHint::UntilFocusLeaves) if keyboard => return button,
        _ => dismissed.set(None),
    }

    let hover_label = label.clone();
    let button =
        button.tooltip(move |window, cx| Tooltip::new(hover_label.clone()).build(window, cx));

    if !keyboard {
        return button;
    }

    button
        .on_prepaint(move |bounds, window, cx| {
            if window.is_window_active() && window.content_mask().bounds.contains(&bounds.center())
            {
                let view = Tooltip::new(label).build(window, cx);
                // GPUI flips around a pointer. A keyboard hint must clear the entire button.
                let height = view
                    .clone()
                    .into_any_element()
                    .layout_as_root(gpui_kit::AvailableSpace::min_size(), window, cx)
                    .height;
                let offset = gpui_kit::px(1.);
                let below = bounds.bottom() + SPACE_S1;
                let y = if below + height + offset <= window.viewport_size().height {
                    below
                } else {
                    (bounds.top() - SPACE_S1 - height - offset).max(Pixels::ZERO)
                };

                window.set_tooltip(AnyTooltip {
                    view,
                    mouse_position: point(bounds.left(), y),
                    check_visible_and_update: Rc::new(move |_, window, _| {
                        focus.is_focused(window) && window.last_input_was_keyboard()
                    }),
                });
            }
        })
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                dismissed.set(Some(DismissedHint::UntilFocusLeaves));
                window.refresh();
                cx.stop_propagation();
            }
        })
}
