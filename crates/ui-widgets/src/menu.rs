//! Shared presentation for launch, context, overflow and value menus.
mod item;
mod mark;
mod picker;
mod picker_drag;
mod picker_motion;
mod pointer;

mod versions;

use crate::design_system::tokens::{
    BUTTON_MEDIUM, ICON_INLINE, ICON_MENU_LEADING, METRIC_MENU_THUMB, METRIC_MENU_THUMB_HOVER,
    SPACE_MICRO, SPACE_S1, SPACE_S2, SPACE_S3, SPACE_TIGHT, STROKE_DIVIDER, TEXT_ACTION, TEXT_BODY,
    TEXT_LABEL, TEXT_MENU_ITEM, compact_window, logical, popover_shadow, ui_length,
};
use crate::design_system::{
    Button, Choice, Continuous, Curve, IconName, InputState, palette, search_field,
};
use crate::glyph::glyph as draw_glyph;
use crate::{column, row};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Div, ElementId, Entity, Focusable as _, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, RenderOnce,
    ScrollStrategy, SharedString, Size, StatefulInteractiveElement as _, Styled as _,
    UniformListScrollHandle, WeakEntity, Window,
    base::{Popover, PopoverState},
    div, px, uniform_list,
};
use item::{Highlight, row_height};
pub use item::{MenuItem, MenuItem as Item};
pub use mark::Mark;
pub(crate) use picker::{attach_picker, take_anchor_fill, take_split_anchor};
pub use pointer::{passive_trigger, pointer};
use std::{rc::Rc, time::Instant};
use versions::Versions;

pub type Handle = WeakEntity<PopoverState>;

pub const PANEL_WIDTH: f32 = logical::METRIC_MENU_WIDTH;

/// Inset on both sides of the panel and row, plus the trailing check and its gap.
pub(crate) fn choice_padding() -> Pixels {
    (SPACE_S2 + SPACE_S3) * 2. + ICON_INLINE + SPACE_MICRO
}

#[derive(Clone)]
pub enum Kind {
    Action {
        glyph: IconName,
        detail: Option<String>,
        danger: bool,
        divider: bool,
    },
    Value {
        selected: bool,
        mark: Option<Mark>,
        count: Option<usize>,
    },
}

pub struct Panel {
    pub width: f32,
    pub entries: Vec<Item>,
}

/// Read the popover's open state independently of hover, focus and selected value.
#[derive(IntoElement)]
pub struct Arrow {
    pub id: &'static str,
    pub open: bool,
    pub size: Pixels,
    pub scale: f32,
}

impl RenderOnce for Arrow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = if cx.reduce_motion() {
            f32::from(self.open)
        } else {
            crate::design_system::selection_amount(self.id.into(), self.open, window, cx)
        };
        let side = ui_length(self.size).to_pixels(window.rem_size());
        draw_glyph(
            IconName::ChevronDown,
            side.into(),
            180. * amount,
            self.scale,
        )
    }
}

/// Standard text trigger for choices. Keep the same glyph mounted across both states.
pub fn choice_button(id: &'static str, label: impl Into<SharedString>, open: bool) -> Button {
    let arrow = Arrow {
        id,
        open,
        size: ICON_INLINE,
        scale: 1.,
    };
    Button::trailing_glyph(id, label, arrow, ICON_INLINE)
}

pub fn attach(
    id: impl Into<ElementId>,
    trigger: Button,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    if button == MouseButton::Left {
        dropdown(id, move |_| picker::action_button(trigger), title, entries)
    } else {
        attach_context(id, trigger, title, entries)
    }
}

/// A trailing cell in a group keeps its own ink and hit box. Use the whole
/// group's logical size for placement, aligned to the cell's bottom right.
pub fn grouped_dropdown(
    id: impl Into<ElementId>,
    button: Button,
    group: Size<Pixels>,
    title: String,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    picker::actions(
        id.into(),
        Anchor::TopRight,
        None,
        Some(group),
        move |_| button.into_any_element(),
        Some(title.into()),
        move |state, cx| Panel {
            width: PANEL_WIDTH,
            entries: entries(state, cx),
        },
    )
}

pub fn dropdown(
    id: impl Into<ElementId>,
    trigger: impl FnOnce(bool) -> Button + 'static,
    title: String,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    anchored_panel(
        id,
        Anchor::TopRight,
        move |open| trigger(open).into_any_element(),
        Some(title),
        move |state, cx| Panel {
            width: PANEL_WIDTH,
            entries: entries(state, cx),
        },
    )
}

/// MochiIconDropdown. Commands and selected values share the same press-slide session.
pub fn icon_dropdown(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    icon: IconName,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    sized_icon_dropdown(id, title, icon, BUTTON_MEDIUM, entries)
}

/// Size only the trigger. The menu and drag targets keep their standard metrics.
pub fn sized_icon_dropdown(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    icon: IconName,
    side: Pixels,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    let title = title.into();
    let label = title.clone();
    let glyph = icon.clone();
    let id = id.into();
    picker::actions(
        id.clone(),
        Anchor::TopRight,
        Some(icon),
        None,
        move |_| {
            Button::icon_only((id, "trigger"), label, glyph)
                .layout_scale(f32::from(side) / f32::from(BUTTON_MEDIUM))
                .variant(crate::design_system::ButtonVariant::Tonal)
                .into_any_element()
        },
        Some(title),
        move |state, cx| Panel {
            width: logical::METRIC_ICON_MENU_WIDTH,
            entries: entries(state, cx),
        },
    )
}

pub fn icon_choices<T: Clone + PartialEq + 'static>(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    choices: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = choices
        .as_ref()
        .iter()
        .find(|item| item.value == current)
        .map_or_else(
            || title.to_owned(),
            |item| format!("{title} · {}", item.text()),
        );
    icon_dropdown(id, label, icon, move |_, _| {
        let choose = Rc::new(choose);
        choices
            .as_ref()
            .iter()
            .enumerate()
            .map(|(i, option)| {
                let choose = choose.clone();
                let value = option.value.clone();
                let kind = Kind::Value {
                    selected: value == current,
                    mark: None,
                    count: None,
                };
                Item::new((id, i), option.text(), kind, move |window, cx| {
                    choose(&value, window, cx)
                })
            })
            .collect()
    })
}

pub fn attach_context(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    title: String,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    pointer::context(id, trigger, Some(title), true, move |state, cx| Panel {
        width: PANEL_WIDTH,
        entries: entries(state, cx),
    })
}

/// The instance grid reserves long press for range selection.
pub fn attach_right_click(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    title: String,
    entries: impl FnOnce(Handle, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    pointer::context(id, trigger, Some(title), false, move |state, cx| Panel {
        width: PANEL_WIDTH,
        entries: entries(state, cx),
    })
}

pub fn attach_choices<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: impl FnOnce(bool) -> Button + 'static,
    title: &'static str,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    attach_choices_with(
        id,
        trigger,
        title,
        options,
        current,
        Presentation::Plain,
        choose,
    )
}

/// Presentation is specific to the field. Stored choices and their selection stay unchanged.
pub enum Presentation<T> {
    Plain,
    /// Fit plain text choices, allowing room for any row to become selected.
    FitLabels,
    Unselected,
    Field(Pixels),
    Icons(fn(&Choice<T>) -> Option<Mark>),
    Versions(fn(&T) -> Option<&str>),
    /// Membership totals indexed by the original choice, even if the list is filtered.
    Counts(Rc<[usize]>),
}

pub fn attach_choices_with<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: impl FnOnce(bool) -> Button + 'static,
    title: impl Into<SharedString>,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    presentation: Presentation<T>,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    picker::attach_picker(
        id,
        move |open, _| trigger(open),
        title.into(),
        options,
        (current, presentation),
        |_, _| px(0.),
        choose,
    )
}

/// Preserve the initial pointer position across the render that opens the popover.
pub fn anchored_panel(
    id: impl Into<ElementId>,
    anchor: Anchor,
    trigger: impl FnOnce(bool) -> AnyElement + 'static,
    title: Option<String>,
    panel: impl FnOnce(Handle, &App) -> Panel + 'static,
) -> AnyElement {
    picker::actions(
        id.into(),
        anchor,
        None,
        None,
        trigger,
        title.map(Into::into),
        panel,
    )
}

fn panel_radius(scale: f32) -> Pixels {
    px(logical::RADIUS_PICKER_MENU * scale)
}

fn menu_shadow(scale: f32, cx: &App) -> Vec<gpui_kit::BoxShadow> {
    let mut layer = popover_shadow(palette(cx).shadow);
    layer.offset *= scale;
    layer.blur_radius *= scale;
    layer.spread_radius *= scale;
    vec![layer]
}

/// Custom content handles its own taps and scrolling, with the same cover as an icon menu.
pub use picker::icon_popover;

pub fn entry(
    id: usize,
    label: &'static str,
    glyph: IconName,
    destructive: bool,
    popup: Handle,
    cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Item {
    let kind = Kind::Action {
        glyph,
        detail: None,
        danger: destructive,
        divider: destructive,
    };

    item(id, label.into(), kind, popup, cx, run)
}

pub fn item(
    id: usize,
    label: SharedString,
    kind: Kind,
    popup: Handle,
    _cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Item {
    MenuItem::new(("menu-item", id), label, kind, move |window, cx| {
        let _ = popup.update(cx, |state, cx| state.dismiss(window, cx));
        run(window, cx);
    })
}

/// A narrow indicator with a wider hit area. GPUI owns the drag and fade behavior.
fn menu_scrollbar(scroll: &UniformListScrollHandle, ink: Hsla) -> Div {
    let clear = gpui_kit::transparent_black();
    let indicator = Scrollbar::vertical(scroll)
        .id("menu-scrollbar")
        .viewport_from_layout()
        .styles(|style| {
            style
                .track(|s| s.width(SPACE_S3).bg(clear))
                .track_hover(|s| s.width(SPACE_S3).bg(clear))
                .track_active(|s| s.width(SPACE_S3).bg(clear))
                .thumb(|s| {
                    s.width(METRIC_MENU_THUMB)
                        .inset(SPACE_MICRO)
                        .bg(ink.opacity(0.45))
                })
                .thumb_hover(|s| {
                    s.width(METRIC_MENU_THUMB_HOVER)
                        .inset(SPACE_MICRO)
                        .bg(ink.opacity(0.7))
                })
                .thumb_active(|s| s.width(METRIC_MENU_THUMB_HOVER).inset(SPACE_MICRO).bg(ink))
        });

    div()
        .absolute()
        .right(-SPACE_S2)
        .top_0()
        .bottom_0()
        .w(SPACE_S3)
        .child(indicator)
}

fn next_enabled(
    count: usize,
    current: Option<usize>,
    key: &str,
    enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        "up" => (1..=count)
            .map(|step| (current.unwrap_or(0) + count - step) % count)
            .find(|&i| enabled(i)),
        "down" => (1..=count)
            .map(|step| (current.unwrap_or(count - 1) + step) % count)
            .find(|&i| enabled(i)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    fn next_enabled(ready: &[bool], current: Option<usize>, key: &str) -> Option<usize> {
        super::next_enabled(ready.len(), current, key, |i| ready[i])
    }

    #[test]
    fn arrows_wrap_past_disabled_items_and_handle_an_empty_menu() {
        let ready = [false, true, false, true];
        assert_eq!(next_enabled(&ready, None, "down"), Some(1));
        assert_eq!(next_enabled(&ready, None, "up"), Some(3));
        assert_eq!(next_enabled(&ready, Some(1), "up"), Some(3));
        assert_eq!(next_enabled(&ready, Some(3), "down"), Some(1));
        assert_eq!(next_enabled(&ready, Some(3), "enter"), None);
        assert_eq!(next_enabled(&[false; 2], None, "up"), None);
        assert_eq!(next_enabled(&[], None, "down"), None);
    }
}
