mod connected;
mod loading;

use std::{cell::Cell, rc::Rc};

use gpui_kit::base::Button as BaseButton;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{Icon, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyTooltip, App, ClickEvent, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Window, accesskit::Toggled,
    canvas, div, point, transparent_black,
};

use super::motion::selection_amount;
use super::press::{FixedAction, FixedButton};
use super::theme::palette;
use super::tokens::{
    BUTTON_MEDIUM, BUTTON_MIN_WIDTH_MEDIUM, BUTTON_MIN_WIDTH_SMALL, BUTTON_PADDING, BUTTON_SMALL,
    CONTROL_MIN_TARGET, FOOTER_ACTION_MIN_WIDTH, ICON_INLINE, ICON_LAUNCH, ICON_MEDIUM,
    LIST_ACTION_PADDING, Palette, RADIUS_NONE, SPACE_S0, SPACE_S1, SPACE_S2, STROKE_CONTROL,
    STROKE_DIVIDER, STROKE_FOCUS, STROKE_FOCUS_OFFSET, TEXT_ACTION, TEXT_LABEL, control_radius,
    ui_length,
};
use super::{Continuous, Curve};
use gpui_kit::assets::IconName;

#[derive(Clone, Copy, Default)]
pub enum ButtonVariant {
    Primary,
    Tonal,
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
    /// Block input and report disabled without flashing the face during a short write.
    Guarded,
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
            ButtonVariant::Tonal => {
                let foreground = colors.text;
                let background = colors.secondary_container;
                Self {
                    background,
                    foreground,
                    hover: background.blend(foreground.opacity(0.08)),
                    pressed: background.blend(foreground.opacity(0.12)),
                }
            }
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
            // A quiet red tint announces the risk. The solid red waits for the confirmation.
            ButtonVariant::DangerOutline => {
                let tint = |amount| {
                    colors
                        .control_surface()
                        .blend(colors.danger.opacity(amount))
                };
                Self {
                    background: tint(0.10),
                    foreground: colors.danger,
                    hover: tint(0.14),
                    pressed: tint(0.20),
                }
            }
            ButtonVariant::AccentGhost => Self {
                foreground: colors.text,
                ..Self::resolve(ButtonVariant::Ghost, colors)
            },
            ButtonVariant::Secondary | ButtonVariant::Outline | ButtonVariant::Ghost => Self {
                background: match variant {
                    ButtonVariant::Ghost => transparent,
                    // Opaque, so the action stays readable over scenery.
                    _ => colors.control_surface(),
                },
                foreground: colors.text,
                hover: colors.surface_hover,
                pressed: colors.surface_pressed,
            },
        }
    }
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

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
        trailing: bool,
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
    if matches!(
        name,
        IconName::Ellipsis | IconName::Play | IconName::Star | IconName::StarFill
    ) {
        return super::action_glyph(name, ui_length(side), motion);
    }

    let glyph = control_glyph(name, side);
    if motion.icon_hover == 0. && motion.icon_depth == 0. {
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
    roll_label: Option<(bool, Pixels)>,
    spoken: Option<SharedString>,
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
    tile: bool,
    grouped: bool,
    touch_target: bool,
    variant: ButtonVariant,
    size: ControlSize,
    state: ButtonState,
    loading: Option<loading::Config>,
    on_click: Option<ClickHandler>,
    fixed: Option<FixedButton>,
    menu_width: Option<Pixels>,
    joined: Option<(Curve, super::ButtonFace)>,
}

thread_local! {
    // Scoped to the synchronous layout of a list row, including focus wrappers.
    // Controls within the row never publish their individual press state.
    static ROW_HIGHLIGHT: Cell<f32> = const { Cell::new(0.) };
}

impl Button {
    /// Only for stationary action rows. A scrolling item or menu trigger must
    /// leave the gesture with its parent.
    pub fn fixed_action(mut self) -> Self {
        self.fixed = Some(FixedButton::Regular);
        self
    }

    /// One control inside a popover. Only presses in the trailing region
    /// bubble to the host. The leading region activates on release.
    pub fn split_action(mut self, menu_width: Pixels) -> Self {
        self.menu_width = Some(menu_width);
        self.fixed = Some(FixedButton::Hero);
        self
    }

    /// Opt a custom icon or chip into the same touch target as an icon button.
    /// The face and the keyboard focus outline retain their layout bounds.
    pub fn touch_target(mut self) -> Self {
        self.touch_target = true;
        self
    }

    pub fn grouped_row(mut self) -> Self {
        self.grouped = true;
        self
    }

    pub fn measure_row(
        row: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, f32) {
        let previous = ROW_HIGHLIGHT.replace(0.);
        let layout = row.request_layout(window, cx);
        (layout, ROW_HIGHLIGHT.replace(previous))
    }

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::from_parts(id.into(), label.into(), ButtonContent::Text)
    }

    // Keep the shared initializer independent of the caller's ID, label and element types.
    fn from_parts(id: ElementId, label: SharedString, content: ButtonContent) -> Self {
        Self {
            id,
            label,
            roll_label: None,
            spoken: None,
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
            tile: false,
            grouped: false,
            touch_target: false,
            variant: ButtonVariant::default(),
            size: ControlSize::default(),
            state: ButtonState::default(),
            loading: None,
            on_click: None,
            fixed: None,
            menu_width: None,
            joined: None,
        }
    }

    pub fn icon_only(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: IconName,
    ) -> Self {
        Self::from_parts(id.into(), label.into(), ButtonContent::Icon(icon))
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
        Self::icon_label(id.into(), label.into(), glyph, scale, false)
    }

    /// Keep the same text metrics and icon slot on either side of a label.
    pub fn trailing_icon(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: IconName,
    ) -> Self {
        Self::icon_label(id.into(), label.into(), glyph, 1., true)
    }

    fn icon_label(
        id: ElementId,
        label: SharedString,
        glyph: IconName,
        scale: f32,
        trailing: bool,
    ) -> Self {
        let width = ICON_INLINE * scale;
        let glyph = match glyph {
            IconName::Download | IconName::Plus | IconName::Star | IconName::StarFill => {
                LabelGlyph::Action(glyph)
            }
            _ => LabelGlyph::Fixed(control_glyph(glyph, width).into_any_element()),
        };
        Self::label_glyph(id, label, glyph, width, trailing).layout_scale(scale)
    }

    fn label_glyph(
        id: ElementId,
        label: SharedString,
        glyph: LabelGlyph,
        glyph_width: Pixels,
        trailing: bool,
    ) -> Self {
        let content = ButtonContent::Labeled {
            glyph,
            glyph_width,
            trailing,
        };
        Self::from_parts(id, label, content)
    }

    pub fn labeled_glyph(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: impl IntoElement,
        glyph_width: Pixels,
    ) -> Self {
        Self::label_glyph(
            id.into(),
            label.into(),
            LabelGlyph::Fixed(glyph.into_any_element()),
            glyph_width,
            false,
        )
    }

    /// Keep an animated trailing glyph in the same slot as a trailing icon.
    pub fn trailing_glyph(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: impl IntoElement,
        glyph_width: Pixels,
    ) -> Self {
        Self::label_glyph(
            id.into(),
            label.into(),
            LabelGlyph::Fixed(glyph.into_any_element()),
            glyph_width,
            true,
        )
    }

    pub fn layout_scale(mut self, scale: f32) -> Self {
        self.layout_scale = scale;
        self
    }

    pub fn back(id: &'static str, destination: &'static str) -> Self {
        let mut back =
            Self::labeled_icon(id, destination, IconName::ArrowLeft).variant(ButtonVariant::Tonal);
        back.spoken = Some(tr_format!("返回{}", destination).into());
        back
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
        self.minimum_width = Some(width.max(CONTROL_MIN_TARGET));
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

    /// Call on both the idle and busy frames. The operation owns the boolean,
    /// and the button owns the delayed indicator and its minimum visible time.
    pub fn loading(mut self, active: bool) -> Self {
        self.loading.get_or_insert_with(Default::default).active = active;
        self
    }

    /// Animate only the caption of a two-state button. Its icon and hit region stay put.
    pub fn roll_label(mut self, forward: bool, span: Pixels) -> Self {
        self.roll_label = Some((forward, span));
        self
    }

    /// Keep this text stable across both states so the wider face sets the slot.
    pub fn loading_label(mut self, label: impl Into<SharedString>) -> Self {
        self.loading.get_or_insert_with(Default::default).label = Some(label.into());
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
        self.on_click = Some(Rc::new(handler));
        self
    }
}

// A slide across the divider must never turn an options gesture into a launch.
fn primary_click(event: &ClickEvent, boundary: Pixels) -> bool {
    match event {
        ClickEvent::Mouse(click) => {
            click.down.position.x < boundary && click.up.position.x < boundary
        }
        ClickEvent::Touch(tap) => tap.position.x < boundary,
        ClickEvent::Keyboard(_) => true,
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
        let requested = self.state == ButtonState::Loading
            || self.loading.as_ref().is_some_and(|config| config.active);
        let pending = self.loading.and_then(|config| {
            let glyph = match &self.content {
                ButtonContent::Text => None,
                ButtonContent::Labeled {
                    glyph_width,
                    trailing,
                    ..
                } => Some((*glyph_width, *trailing)),
                // Icon-only actions keep immediate feedback. Custom artwork owns its status.
                _ => return None,
            };
            Some(config.frame(&self.id, requested, glyph, window, cx))
        });
        let busy = requested || pending.as_ref().is_some_and(|frame| frame.shown);
        let loading = busy && self.state != ButtonState::Disabled;
        let ready = !busy && self.state == ButtonState::Ready;
        let guarded = self.state == ButtonState::Guarded;
        let dimmed = !ready && !loading && !guarded;
        let description = pending
            .as_ref()
            .and_then(|frame| frame.label.clone())
            .filter(|text| *text != self.label);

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
        let compact = super::tokens::compact_window(window);
        let touch = window.last_input_was_touch();
        let curved = !custom && (compact || !content_selection);
        // Keep the baseline and separators stationary while the press spring settles.
        let list_row =
            row || (self.full_width && self.tile && matches!(self.variant, ButtonVariant::Ghost));
        let still = if compact { list_row } else { flush || row };
        let icon_only = matches!(self.content, ButtonContent::Icon(_));
        let safe_icon = icon_only && !matches!(self.content, ButtonContent::Icon(IconName::Trash));
        let pointer_icon = icon_only && !touch;
        let elastic_icon = icon_only && curved && !still;
        let action = matches!(
            self.content,
            ButtonContent::Labeled {
                glyph: LabelGlyph::Action(_),
                ..
            }
        );
        let duration = if (pointer_icon && !elastic_icon) || action {
            std::time::Duration::from_millis(ICON_HOVER_MS)
        } else if curved {
            super::tokens::MOTION_FAST
        } else {
            duration
        };
        let reduce = cx.reduce_motion();
        let split = self
            .menu_width
            .map(|width| (width, Rc::new(Cell::new(Pixels::ZERO))));
        let on_click = if !ready {
            None
        } else if pending.is_some() {
            self.on_click
                .map(|handler| loading::once(handler, window.current_view()))
        } else {
            self.on_click
        };
        let on_click = match (on_click, &split) {
            (Some(handler), Some((_, boundary))) => {
                let boundary = boundary.clone();
                let click: ClickHandler = Rc::new(move |event, window, cx| {
                    if primary_click(event, boundary.get()) {
                        handler(event, window, cx);
                    }
                });
                Some(click)
            }
            (handler, _) => handler,
        };
        let fixed = self
            .fixed
            .zip(on_click.as_ref())
            .map(|(kind, handler)| FixedAction::new(kind, focus.clone(), handler.clone()));
        let (motion, observer, keys) = if ready && (!reduce || custom || curved || fixed.is_some())
        {
            let follow = !reduce
                && self.joined.is_none()
                && (split.is_some()
                    || (curved && !still && (!icon_only || self.surface_opacity > 0.)));
            let (sample, listener, keys) = super::press::input_feedback(
                self.id.clone(),
                duration,
                reduce,
                follow,
                self.grouped,
                fixed,
                on_click.is_some() && focus.is_focused(window),
                window,
                cx,
            );
            (sample, Some(listener), keys)
        } else {
            (Default::default(), None, None)
        };
        let motion = if self.grouped {
            ROW_HIGHLIGHT.set(motion.depth);
            super::ButtonMotion::default()
        } else {
            motion
        };
        // Keep the instantaneous state layer when motion is reduced, without moving the face.
        let depth = if reduce || custom || pointer_icon || (curved && still) {
            0.
        } else {
            motion.depth
        };

        let compression = if custom { 0. } else { motion.depth.max(0.) };
        let ring_outset = STROKE_FOCUS + STROKE_FOCUS_OFFSET;
        let (ring_curve, ring_inset, ring_top) = match self.focus_face {
            Some(FocusFace::Inside { curve, top }) => (Some(curve), Pixels::ZERO, top),
            Some(FocusFace::Outside(face)) => (Some(face.focus_ring()), -ring_outset, -ring_outset),
            None => {
                let continuous = curved || compact;
                (
                    continuous.then_some(Curve::Focus),
                    -ring_outset,
                    -ring_outset,
                )
            }
        };

        // The animated face paints its own fill, so its label follows the same tint.
        let accent_icon = pointer_icon
            && matches!(
                self.variant,
                ButtonVariant::Ghost | ButtonVariant::Outline | ButtonVariant::Secondary
            );
        let favorite = matches!(
            self.content,
            ButtonContent::Icon(IconName::StarFill)
                | ButtonContent::Labeled {
                    glyph: LabelGlyph::Action(IconName::StarFill),
                    ..
                }
        );
        let foreground = if favorite && (ready || guarded) {
            colors.accent_ink
        } else if self.joined.is_some() {
            colors.text
        } else if accent_icon {
            style
                .foreground
                .blend(colors.accent_ink.opacity(motion.hover))
        } else if curved && !compact && matches!(self.variant, ButtonVariant::AccentGhost) {
            let amount = motion.tint.max(motion.depth).clamp(0., 1.);
            style.foreground.blend(colors.on_selected.opacity(amount))
        } else {
            style.foreground
        };
        let selected = self.selection.is_some_and(|(selected, _)| selected);

        let selection = if let Some((selected, _)) = self.selection
            && !content_selection
        {
            selection_amount(self.id.clone(), selected, window, cx)
        } else {
            0.
        };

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
        let compact_row = compact && row;
        // Hover and keyboard focus preview the selection of a compact row.
        let shown = if compact_row && ready && !row_press {
            selection.max(motion.hover).max(f32::from(show_focus))
        } else {
            selection
        };
        let foreground = if compact_row {
            foreground.blend(colors.on_selected.opacity(shown))
        } else {
            foreground
        };

        let selected_background = if row_press {
            let base = selection_background(selection);
            if selection > 0. {
                base.blend(
                    colors
                        .text
                        .opacity(0.12 * compression * self.surface_opacity),
                )
            } else {
                style.pressed.opacity(compression * self.surface_opacity)
            }
        } else {
            selection_background(shown)
        };

        let scale = self.layout_scale;
        let min_height = self.size.min_height() * scale;

        // Keep explicit widths, inline actions, and custom artwork in their own grids.
        let minimum_width = self.minimum_width.unwrap_or_else(|| {
            if !compact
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
                CONTROL_MIN_TARGET
            }
        });
        let target = min_height.max(CONTROL_MIN_TARGET * scale);
        let regular = matches!(self.size, ControlSize::Medium)
            && !row
            && !flush
            && !self.full_width
            && self.padding.is_none();
        // Custom padding changes the frame of a standard desktop action, not its lettering.
        let standard = !compact
            && matches!(self.size, ControlSize::Medium)
            && !row
            && !flush
            && !self.full_width;
        let label_style = if regular || standard {
            TEXT_ACTION
        } else {
            TEXT_LABEL
        };
        #[cfg(feature = "dev-shell")]
        let [s1, s2, s3] = super::dev::geometry().spacing;
        #[cfg(not(feature = "dev-shell"))]
        let [s1, s2, s3] = [SPACE_S1, SPACE_S2, super::tokens::SPACE_S3];
        let padding = self.padding.unwrap_or(if row {
            (LIST_ACTION_PADDING, LIST_ACTION_PADDING)
        } else if regular {
            (BUTTON_PADDING, s1)
        } else {
            (s3, s1)
        });

        let radius = if custom {
            RADIUS_NONE
        } else {
            control_radius()
        };

        let face = self.joined.map_or_else(
            || motion.button_face(f32::from(window.rem_size()) / 16.),
            |(edge, group)| connected::half(group, edge),
        );
        let glyph_scale = scale * face.scale;
        let label = || {
            let slot = div().min_w_0().truncate().text_center();
            let text = if let Some((forward, span)) = self.roll_label {
                let slot = slot.w(ui_length(span * scale)).flex().justify_center();
                let slot = label_style.label_group_scaled(slot, &self.label, scale);
                label_style.apply_scaled(slot, scale).child(
                    super::content::text::selection_text(
                        "button-choice",
                        self.label.clone(),
                        usize::from(forward),
                    )
                    .centered_in_slot(),
                )
            } else {
                label_style.label_scaled(slot, self.label.clone(), scale)
            };
            if self.joined.is_some() {
                return text;
            }

            // Press motion moves the slot independently of the text baseline.
            div()
                .min_w_0()
                .relative()
                .left(face.offset.x)
                .top(face.offset.y)
                .child(text)
        };
        let content = match self.content {
            ButtonContent::Text => label().into_any_element(),
            ButtonContent::Icon(_) if loading => super::controls::loading_glyph(foreground)
                .size(ui_length(ICON_MEDIUM * scale))
                .into_any_element(),
            ButtonContent::Icon(name) if elastic_icon => {
                // MochiIconButton uses the same ButtonCore spring as its container.
                // Keep the slot fixed even when the glyph follows an off-center press.
                let side = ICON_MEDIUM * scale;
                let glyph = if matches!(
                    name,
                    IconName::Ellipsis | IconName::Play | IconName::Star | IconName::StarFill
                ) {
                    let mut ink = motion;
                    ink.icon_depth = 0.;
                    super::action_glyph(name, ui_length(side * face.scale), ink)
                } else {
                    let zoom = gpui_kit::size(face.scale, face.scale);
                    control_glyph(name, side)
                        .transform(gpui_kit::Transformation::scale(zoom))
                        .into_any_element()
                };
                div()
                    .relative()
                    .left(face.offset.x)
                    .top(face.offset.y)
                    .size(ui_length(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph)
                    .into_any_element()
            }
            ButtonContent::Icon(name) if pointer_icon => {
                animated_icon(name, ICON_MEDIUM * scale, motion)
            }
            ButtonContent::Icon(name) => scaled_icon(name, glyph_scale).into_any_element(),
            ButtonContent::Labeled {
                glyph,
                glyph_width,
                trailing,
            } => {
                let icon = div()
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
                    });
                // A labeled loading face replaces the icon separately from the text.
                if pending.as_ref().is_some_and(|p| p.label.is_some()) {
                    icon.into_any_element()
                } else {
                    div()
                        .flex()
                        .when(self.joined.is_some(), |row| {
                            row.relative().left(face.offset.x).top(face.offset.y)
                        })
                        .when(trailing, |row| row.flex_row_reverse())
                        .min_w_0()
                        .items_center()
                        .gap(ui_length(s2 * scale))
                        .child(icon)
                        .child(label())
                        .into_any_element()
                }
            }
            ButtonContent::Custom(content) => content,
            // During a menu handoff its surface owns the hover tint. Preserve
            // the glyph motion and the original focus and pointer target.
            ButtonContent::Animated { paint, .. } => paint(super::ButtonMotion {
                tint: motion.tint * self.surface_opacity,
                ..motion
            }),
        };

        let content = if let Some(frame) = pending {
            let face = loading::Content {
                idle: content,
                label: &self.label,
                style: &label_style,
                scale,
                gap: s2 * scale,
                color: foreground,
                offset: face.offset,
            };
            window.with_element_namespace(self.id.clone(), |window| frame.render(face, window, cx))
        } else {
            content
        };

        let inset_face = curved || (depth != 0. && !list_row);

        // An action without a resting fill must not gain weight by becoming unavailable.
        let outlined = matches!(self.variant, ButtonVariant::Outline);
        let disabled_fill = if (style.background.a == 0. || outlined) && !selected {
            style.background.opacity(self.surface_opacity)
        } else {
            colors.surface_disabled.opacity(self.surface_opacity)
        };

        let painted = |color| {
            if inset_face || custom {
                transparent_black()
            } else {
                color
            }
        };

        let expand = (self.touch_target || safe_icon)
            && on_click.is_some()
            && self.fixed.is_none()
            && self.joined.is_none()
            && !matches!(
                self.variant,
                ButtonVariant::Danger | ButtonVariant::DangerOutline | ButtonVariant::Warning
            );
        let button = BaseButton::new(self.id.clone())
            .when(expand, |button| {
                button.touch_target_min(super::tokens::CONTROL_TOUCH_MIN_TARGET)
            })
            .track_focus(&focus)
            .when_some(keys, |button, keys| keys.bind(button, window))
            .accessibility_label(self.spoken.unwrap_or_else(|| self.label.clone()))
            .disabled(!ready)
            .relative()
            .min_w(ui_length(minimum_width * scale))
            .min_h(ui_length(min_height))
            .when_some(self.fill_height, |button, minimum| {
                button
                    .flex_grow(1.)
                    .min_h(ui_length((minimum * scale).max(min_height)))
            })
            .when(icon_only, |button| {
                button.size(ui_length(target)).flex_shrink_0()
            })
            .when(!icon_only, |button| {
                button
                    .px(ui_length(padding.0 * scale))
                    .py(ui_length(padding.1 * scale))
            })
            .rounded(radius)
            .when(
                !regular && !row && !content_selection && !custom,
                |button| button.border(STROKE_CONTROL),
            )
            .bg(painted(selected_background))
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
                            .bg(painted(selected_background))
                            .text_color(colors.on_selected)
                    })
                    .disabled(|disabled| {
                        disabled.when(dimmed, |disabled| {
                            disabled
                                .bg(painted(disabled_fill))
                                .text_color(colors.text_disabled)
                                .border_color(transparent_black())
                        })
                    })
            })
            .when(ready, |button| button.cursor_pointer())
            .when(
                ready
                    && !self.grouped
                    && !inset_face
                    && !custom
                    && (!selected || content_selection),
                |button| {
                    let feedback = |style: StyleRefinement, background: Hsla| {
                        let style = style.bg(background.opacity(self.surface_opacity));
                        if !compact && matches!(self.variant, ButtonVariant::AccentGhost) {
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
            .when(busy, |button| {
                button
                    .aria_description(description.unwrap_or_else(|| tr!("正在处理").into()))
                    .on_key_down(|event, window, cx| {
                        let key = &event.keystroke;
                        let modifiers = &key.modifiers;
                        if !modifiers.control
                            && !modifiers.alt
                            && !modifiers.platform
                            && loading::activation(&key.key)
                        {
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    })
            })
            .when_some(split, |button, (width, boundary)| {
                let measured = boundary.clone();
                let primary = on_click.clone();
                button
                    .on_prepaint(move |bounds, _, _| measured.set(bounds.right() - width))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |event, _, cx| {
                        if event.position.x < boundary.get() {
                            cx.stop_propagation();
                        }
                    })
                    .on_action(
                        move |action: &gpui_kit::base::actions::Confirm, window, cx| {
                            if action.secondary {
                                cx.propagate();
                            } else if ready && let Some(handler) = &primary {
                                handler(&ClickEvent::default(), window, cx);
                            }
                        },
                    )
                    .on_key_down(|event, window, cx| {
                        if event.keystroke.key == "down" {
                            let open = gpui_kit::base::actions::Confirm { secondary: true };
                            window.dispatch_action(Box::new(open), cx);
                            cx.stop_propagation();
                        }
                    })
            })
            .when_some(on_click, |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .children(observer)
            .when(inset_face, |button| {
                let bordered = !regular && !row && !content_selection;
                let stroke = if bordered {
                    STROKE_CONTROL
                } else {
                    Pixels::ZERO
                };

                let fill = if self.joined.is_some() {
                    let amount = motion.tint.clamp(0., 1.) * 0.08;
                    colors.text.opacity(amount + (0.12 - amount) * compression)
                } else if curved && dimmed {
                    disabled_fill
                } else if curved && row {
                    selected_background
                } else if curved && selection > 0. {
                    colors.accent_layer(selected_background, motion.tint, compression)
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
                    selected_background.blend(colors.text.opacity(0.12 * compression))
                } else if selected_background.a == 0. {
                    style.pressed.opacity(self.surface_opacity * compression)
                } else {
                    style
                        .background
                        .blend(style.pressed.opacity(compression))
                        .opacity(self.surface_opacity)
                };

                button.child(
                    face.place(div(), stroke)
                        .rounded(radius)
                        .bg(fill)
                        .when(curved, |face| {
                            face.g2(self.joined.map_or(Curve::Control, |(edge, _)| edge))
                        }),
                )
            })
            .child(content)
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

        let button = if icon_only
            && ready
            && !touch
            && !gpui_kit::base::GlobalState::is_in_deferred_context(cx)
        {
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{MouseClickEvent, px};

    #[test]
    fn split_primary_requires_press_and_release_before_the_divider() {
        let main = |down, up| {
            let mut click = MouseClickEvent::default();
            click.down.position.x = px(down);
            click.up.position.x = px(up);
            primary_click(&ClickEvent::Mouse(click), px(125.5))
        };
        assert!(main(50., 125.));
        assert!(!main(125.5, 125.5));
        assert!(!main(150., 100.));
        assert!(!main(100., 150.));
        assert!(primary_click(&ClickEvent::default(), px(125.5)));
    }
}
