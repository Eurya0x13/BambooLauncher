//! Toolbar fields and filter panels shared by PC and Android pages.
use super::{choose, filter_feedback};
use crate::design_system::animated_icon;
use crate::design_system::{
    Button, Choice, Continuous as _, Curve, IconName, SelectFieldState, elastic_viewport, palette,
    tokens::*,
};
use crate::design_system::{ButtonState, ButtonVariant, Spring};
use crate::feedback::chip::{self, Kind};
use crate::menu;
use crate::{column, row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Entity, FontWeight, InteractiveElement as _, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use std::{cell::Cell, time::Instant};

impl super::FilterPlacement {
    /// Keep short fields equal. Only a label wider than its share borrows from the rest.
    pub fn slots<const N: usize>(widths: [f32; N], available: f32) -> [f32; N] {
        let fitted = crate::action::fit_action_widths(widths, available);
        let mut order = fitted;
        order.sort_unstable_by(|a, b| b.total_cmp(a));
        let mut room = available;
        for (i, width) in order.into_iter().enumerate() {
            let share = room / (N - i) as f32;
            if width <= share {
                return fitted.map(|slot| slot.max(share));
            }
            room -= width;
        }
        fitted
    }
}

/// The number of changed filters.
fn count_badge(count: usize, c: Palette) -> Div {
    row()
        .flex_none()
        .justify_center()
        .min_w(ui_length(ICON_INLINE))
        .h(ui_length(ICON_INLINE))
        .px(ui_length(SPACE_S1))
        .bg(c.accent)
        .g2(Curve::Pill)
        .text_color(c.on_accent)
        .child(
            TEXT_CAPTION
                .label(div(), count.to_string())
                .font_weight(FontWeight::SEMIBOLD),
        )
}

/// One group of filter values. Wrap at the panel edge and scroll the groups together.
/// `first` replaces a longer default such as "all versions" with a short word.
pub fn choice_chips<T: Clone + PartialEq + 'static>(
    id: &'static str,
    title: &'static str,
    first: Option<&'static str>,
    options: &[Choice<T>],
    field: &Entity<SelectFieldState<T>>,
    compact: bool,
    cx: &App,
) -> Div {
    let c = palette(cx);
    let current = field.read(cx).selected_value().cloned();
    let chips = options.iter().enumerate().map(|(index, choice)| {
        let label: SharedString = match first {
            Some(text) if index == 0 => text.into(),
            _ => choice.text(),
        };
        let active = current
            .as_ref()
            .map_or(index == 0, |value| *value == choice.value);
        let value = choice.value.clone();
        let field = field.clone();
        let spoken = format!("{title} - {label}");
        let button = chip::choice((id, index), spoken, label, active, Kind::Single)
            .on_click(move |_, window, cx| choose(&field, &value, window, cx));

        div().flex_none().max_w_full().child(button)
    });
    let strip = row()
        .id(SharedString::from(format!("{id}-values")))
        .role(Role::Group)
        .aria_label(title)
        .gap(ui_length(SPACE_S2))
        .w_full()
        .flex_wrap()
        .children(chips);

    column()
        .flex_none()
        .w_full()
        .gap(ui_length(if compact { SPACE_S1 } else { SPACE_S2 }))
        .child(
            TEXT_LABEL
                .apply(div())
                .text_color(c.text_muted)
                .child(title),
        )
        .child(strip)
}

/// An active filter can be dropped without opening its menu.
pub fn clearable_filter<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: impl Into<SharedString>,
    menu: Div,
    active: bool,
    field: &Entity<SelectFieldState<T>>,
    reset: T,
    page_focus: &gpui_kit::FocusHandle,
    cx: &App,
) -> Div {
    let c = palette(cx);

    if !active {
        return menu;
    }

    let field = field.clone();
    let page_focus = page_focus.clone();
    let clear = Button::animated(id, label, 160, move |f| {
        row()
            .justify_center()
            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
            .w(ui_length(BUTTON_MEDIUM))
            .bg(filter_feedback(c, f.tint, f.depth))
            .g2(Curve::Right)
            .text_color(c.text_muted.blend(c.text.opacity(f.tint)))
            .child(animated_icon(IconName::X, ICON_INLINE, f))
    })
    .touch_target()
    .focus_inside(Curve::Right)
    .on_click(move |event, window, cx| {
        // The clear button disappears. Keep shortcuts routed to the visible page.
        if matches!(event, gpui_kit::ClickEvent::Keyboard(_)) {
            window.focus_prev(cx);
        } else {
            page_focus.focus(window, cx);
        }
        choose(&field, &reset, window, cx);
    });

    row()
        .gap_0()
        .bg(c.surface_selected)
        .g2(Curve::Control)
        .child(menu.flex_1())
        .child(clear)
}

/// A single-choice filter on a toolbar without space for a full strip.
pub fn filter_picker<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: &'static str,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    active: bool,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> gpui_kit::AnyElement {
    let label = tr!("展开筛选");
    menu::attach_choices(
        id,
        move |open| {
            Button::icon_only(trigger, label, IconName::Funnel)
                .variant(ButtonVariant::Ghost)
                .selected(open || active)
        },
        label,
        options,
        current,
        choose,
    )
}

/// Opens the filter panel. The number counts changed menus and never moves the toolbar.
pub fn filter_button(
    id: &'static str,
    open: bool,
    count: usize,
    c: Palette,
    bind: impl FnOnce(Button) -> Button,
) -> Div {
    let action = if open {
        tr!("收起筛选")
    } else {
        tr!("展开筛选")
    };
    let label = if count > 0 {
        format!("{action} · {count}")
    } else {
        action.to_owned()
    };
    let button = Button::icon_only(id, label, IconName::Funnel).variant(ButtonVariant::Tonal);
    div()
        .relative()
        .flex_none()
        .child(bind(button))
        .when(count > 0, |slot| {
            slot.child(
                count_badge(count, c)
                    .absolute()
                    .top(ui_length(-SPACE_MICRO))
                    .right(ui_length(-SPACE_MICRO)),
            )
        })
}

pub fn filter_toggle(
    id: &'static str,
    open: bool,
    count: usize,
    cx: &App,
    toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    filter_button(id, open, count, palette(cx), |button| {
        button.on_click(toggle)
    })
}

/// The words on a filter panel.
pub struct FilterText {
    pub title: &'static str,
    pub finish: SharedString,
}

/// A sheet stays mounted through its exit. Reopening retargets the same spring.
pub struct FilterSheet {
    amount: f32,
    open: bool,
}

impl FilterSheet {
    pub fn frame(id: &'static str, open: bool, window: &mut Window, cx: &mut App) -> Option<Self> {
        let now = Instant::now();
        let state = window.use_keyed_state(id, cx, |_, _| Cell::new(Spring::rest(0., now)));
        let state = state.read(cx);
        let mut track = state.get();
        #[cfg(target_os = "android")]
        if open {
            let back = crate::design_system::BackPreview::current(window, cx).drawer;
            if back > 0. {
                let amount = 1. - back * 0.5;
                state.set(Spring::rest(amount, now));
                return Some(Self { amount, open });
            }
        }
        let frame = Self::sample(&mut track, open, now, cx.reduce_motion());
        state.set(track);
        if track.moving(now) {
            window.request_animation_frame();
        }
        frame
    }

    fn sample(track: &mut Spring, open: bool, now: Instant, reduced: bool) -> Option<Self> {
        let target = f32::from(open);
        *track = if reduced {
            Spring::rest(target, now)
        } else {
            track.aim(target, now, MOTION_FAST)
        };

        let amount = track.position(now).clamp(0., 1.);
        // An invisible scrim must never intercept a click or reappear due to velocity.
        if !open && amount < 1. / 255. {
            *track = Spring::rest(0., now);
            return None;
        }
        Some(Self { amount, open })
    }
}

/// Filters of a touch page stand on its right side, from the top edge to the bottom. A tap
/// on the dimmed page closes them and never reaches the results.
pub fn filter_sheet(
    frame: FilterSheet,
    text: FilterText,
    body: Div,
    changed: bool,
    reset: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    close: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    use gpui_kit::{anchored, deferred, point, px};

    let c = palette(cx);
    let FilterSheet { amount, open } = frame;
    let safe = crate::safe_area::safe_insets(window).0;
    let view = window.viewport_size();
    let rem = window.rem_size();
    let space = |length| ui_length(length).to_pixels(rem);
    // The background runs under the cutout. Keep its width out of the fields' budget.
    let width = METRIC_FILTER_SHEET.max(space(METRIC_FILTER_SHEET)) + safe.right;
    let bottom = safe.bottom + crate::safe_area::home_indicator(safe.bottom);
    let close = std::rc::Rc::new(close);
    let outside = close.clone();
    let dismiss = close.clone();
    let FilterText { title, finish } = text;

    let heading = row()
        .flex_none()
        .gap(ui_length(SPACE_S2))
        .child(
            TEXT_H3
                .label(div().flex_1().min_w_0().truncate(), title)
                .text_color(c.text),
        )
        .child(
            Button::icon_only("close-filters", tr!("关闭"), IconName::Close)
                .variant(ButtonVariant::Ghost)
                .on_click(move |event, window, cx| dismiss(event, window, cx)),
        );
    let actions = row()
        .flex_none()
        .flex_wrap()
        .justify_between()
        .gap(ui_length(SPACE_S2))
        .child(
            Button::new("reset-filters", tr!("清除筛选"))
                .tile()
                .variant(ButtonVariant::Ghost)
                .state(ButtonState::disabled_if(!changed))
                .on_click(reset),
        )
        .child(
            Button::new("finish-filters", finish)
                .tile()
                .variant(ButtonVariant::Primary)
                .on_click(move |event, window, cx| close(event, window, cx)),
        );
    // GPUI clips both axes of the scroll view. Let the chip spring paint
    // into the sheet gutter, including at the first and last scroll positions.
    let gutter = space(SPACE_S5);
    let fields = div()
        .id("filter-fields")
        .flex_1()
        .min_h_0()
        .mx(-gutter)
        .child(div().px(gutter).py(ui_length(SPACE_S1)).child(body));
    let panel = column()
        .absolute()
        .top_0()
        .bottom_0()
        .right(space(SPACE_S6) * (amount - 1.))
        .opacity(amount)
        .w(width.min(view.width - safe.left))
        .bg(c.paper())
        .g2(Curve::FloatingLeft)
        .pt(space(SPACE_S2) + safe.top)
        .pb(space(SPACE_S2) + bottom)
        .pl(gutter)
        .pr(gutter + safe.right)
        .gap(ui_length(SPACE_S1))
        .occlude()
        .id("filter-sheet")
        .role(Role::Group)
        .aria_label(title)
        .child(heading)
        .child(elastic_viewport(fields))
        .child(actions);
    let layer = div()
        .relative()
        .w(view.width)
        .h(view.height)
        .child(
            div()
                .id("filter-outside")
                .absolute()
                .inset_0()
                .bg(c.scrim.opacity(amount))
                .occlude()
                .on_click(move |event, window, cx| outside(event, window, cx)),
        )
        .child(panel)
        .when(!open, |layer| {
            layer.child(div().absolute().inset_0().occlude())
        });

    // Lift the panel above the top bar, but keep it below menus.
    let origin = point(px(0.), px(0.));
    div()
        .absolute()
        .child(deferred(anchored().position(origin).child(layer)).with_priority(10))
}

/// A single-select chip with the same live count in its visible and spoken labels.
pub fn counted_filter(
    id: impl Into<gpui_kit::ElementId>,
    label: &str,
    count: usize,
    active: bool,
) -> Button {
    let text: SharedString = format!("{label} {count}").into();
    chip::choice(id, text.clone(), text, active, Kind::Single)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_bar_shares_spare_room_until_a_combined_label_needs_it() {
        use super::super::FilterPlacement as Filter;
        assert_eq!(Filter::slots([102., 94., 68., 80.], 488.), [122.; 4]);
        assert_eq!(
            Filter::slots([102., 164., 68., 80.], 488.),
            [108., 164., 108., 108.]
        );
        assert_eq!(
            Filter::slots([110., 400., 72., 91.], 486.),
            [110., 213., 72., 91.]
        );
    }

    #[test]
    fn filter_sheet_reverses_in_place_and_drops_the_scrim_when_hidden() {
        let start = Instant::now();
        let mut track = Spring::rest(0., start);
        assert!(FilterSheet::sample(&mut track, false, start, false).is_none());
        assert!(FilterSheet::sample(&mut track, true, start, false).is_some());

        let middle = start + MOTION_FAST / 4;
        let amount = track.position(middle);
        assert!(amount > 0. && amount < 1.);
        let close = FilterSheet::sample(&mut track, false, middle, false).unwrap();
        assert_eq!(close.amount, amount);
        assert!(!close.open);

        let end = middle + MOTION_FAST;
        assert!(FilterSheet::sample(&mut track, false, end, false).is_none());
        let reduced = FilterSheet::sample(&mut track, true, end, true).unwrap();
        assert_eq!(reduced.amount, 1.);
        assert!(FilterSheet::sample(&mut track, false, end, true).is_none());
        assert!(!track.moving(end));
    }
}
