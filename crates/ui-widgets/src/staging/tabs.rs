//! Tab text, hit targets and the animated marker share the same measured slots.
mod gesture;
pub(crate) use gesture::PageSwipe;
mod viewport;
pub use viewport::TabViewport;

use super::{line_width, units};
use crate::action::fit_action_widths;
use crate::design_system::{
    Button, Continuous as _, Curve, MarkerFrame, PickerBar, palette, tokens::*,
};
use crate::row;
use gpui_kit::{
    App, Div, FontWeight, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

fn text_tab_width(text: f32, pad: f32) -> f32 {
    (text + 2. * pad).max(logical::METRIC_TAB_MIN)
}

/// Unscaled slot shared by scroll-to-selection and the measured strip.
pub fn scrollable_tab_width(label: &str, window: &Window) -> f32 {
    let scale = f32::from(window.rem_size()) / 16.;
    let mut style = window.text_style();
    style.font_weight = FontWeight::MEDIUM;
    let text = (line_width(label, TEXT_BODY.size * scale, &style, window) / scale).ceil();
    tab_width(text)
}

fn tab_width(text: f32) -> f32 {
    (text + 2. * logical::SPACE_S4).max(f32::from(BUTTON_LARGE))
}

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiTabRow.kt: derive the underline and label colors from the same fractional index.
struct Tab<T> {
    value: T,
    label: SharedString,
    width: f32,
}

fn render_tabs<T: Copy + Eq, const N: usize>(
    frame: MarkerFrame,
    id: &'static str,
    items: [Tab<T>; N],
    selected: T,
    separator: f32,
    dragging: bool,
    cx: &App,
    bind: impl Fn(T, Button) -> Button,
) -> Div {
    let colors = palette(cx);
    let mut end = 0.;
    let slots = items.each_ref().map(|item| {
        let slot = [end, item.width];
        end += item.width + separator;
        slot
    });
    let line = frame.tab_line(&slots, f32::from(METRIC_TAB_INDICATOR_HEIGHT));
    let indicator = line.map(|[left, width]| {
        div()
            .absolute()
            .bottom_0()
            .left(units(left))
            .w(units(width))
            .h(ui_length(METRIC_TAB_INDICATOR_HEIGHT))
            .bg(colors.on_selected.opacity(frame.width))
            .g2(Curve::Pill)
    });

    let buttons = items.into_iter().enumerate().map(|(i, item)| {
        let Tab {
            value,
            label,
            width,
        } = item;
        let tint = frame.tab_color(i, colors);
        let button = Button::animated(
            (id, i),
            label.clone(),
            MOTION_FADE_OUT.as_millis() as u64,
            move |motion| {
                let text = div().min_w_0().truncate().text_ellipsis_middle();
                row()
                    .relative()
                    .w(units(width))
                    .h(ui_length(BUTTON_LARGE))
                    .px(ui_length(SPACE_S1))
                    .justify_center()
                    .child(frame.tab_face(colors, motion, if dragging { 0. } else { 1. }))
                    .text_color(tint)
                    .child(TEXT_BODY.label(text, label).font_weight(FontWeight::MEDIUM))
            },
        )
        .focus_inside(frame.curve)
        .selected_in_content(value == selected);
        bind(value, button)
    });

    // Flex shrink would move the labels without moving the measured line.
    row()
        .relative()
        .min_w(units((end - separator).max(0.)))
        .gap(units(separator))
        .children(indicator)
        .children(buttons)
}

/// Spend the outer half of each label's padding before scrolling. Never squeeze
/// the text or the minimum target. Use these same slots for the marker and drag.
fn fit_tab_padding<const N: usize>(natural: [f32; N], viewport: f32) -> [f32; N] {
    let overflow = natural.iter().sum::<f32>() - viewport;
    if overflow <= 0. {
        return natural;
    }

    let budget = 2. * (logical::SPACE_S4 - logical::SPACE_S2);
    let removable = natural.map(|w| (w - f32::from(BUTTON_LARGE)).clamp(0., budget));
    let total = removable.iter().sum::<f32>();
    if total == 0. {
        return natural;
    }
    let fraction = (overflow / total).min(1.);
    // Let layout snap the edges. Rounding each share would move every tab
    // by a whole unit as soon as the strip overflows by a fraction of one.
    std::array::from_fn(|i| natural[i] - removable[i] * fraction)
}

fn measure_tabs<T, const N: usize>(
    items: [(T, SharedString); N],
    width: f32,
    window: &Window,
) -> [Tab<T>; N] {
    let mut tabs = items.map(|(value, label)| Tab {
        value,
        width: scrollable_tab_width(&label, window),
        label,
    });
    let natural = tabs.each_ref().map(|tab| tab.width);
    for (tab, slot) in tabs.iter_mut().zip(fit_tab_padding(natural, width)) {
        tab.width = slot;
    }
    tabs
}

fn fill_slots<const N: usize>(minimum: [f32; N], width: f32) -> Option<[f32; N]> {
    let spare = width - minimum.iter().sum::<f32>();
    if N == 0 || spare < 0. {
        return None;
    }

    Some(minimum.map(|width| width + spare / N as f32))
}

/// Share the spare space equally after measuring each label. Let callers use a
/// menu when even the minimum touch targets and their labels would overflow.
pub fn segmented_tabs<T: Copy + Eq + 'static, const N: usize>(
    id: &'static str,
    items: [(T, SharedString); N],
    selected: T,
    width: f32,
    window: &Window,
    cx: &App,
    select: impl Fn(&T, &mut gpui_kit::Window, &mut App) + 'static,
) -> Option<Div> {
    let inner = width - 2. * logical::SPACE_MICRO;
    let scale = f32::from(window.rem_size()) / 16.;
    let mut style = window.text_style();
    style.font_weight = FontWeight::SEMIBOLD;
    let minimum = items.each_ref().map(|(_, label)| {
        let size = TEXT_SETTINGS_FOOTNOTE.size * scale;
        let text = line_width(label, size, &style, window) / scale;
        text_tab_width(text.ceil(), logical::SPACE_S1)
    });
    let widths = fill_slots(minimum, inner)?;
    let index = items.iter().position(|(value, _)| *value == selected)?;
    let values = items.each_ref().map(|(v, _)| *v);
    Some(PickerBar::categories(
        id,
        items.map(|(_, label)| label),
        widths,
        index,
        cx,
        move |at, window, cx| select(&values[*at], window, cx),
    ))
}

fn counted_labels<const N: usize>(
    items: [(&'static str, usize, bool); N],
    width: f32,
    measure: impl Fn(&str) -> f32,
) -> [(SharedString, f32); N] {
    let mut labels = items.map(|(label, count, _)| {
        let text = format!("{label} {count}");
        let width = measure(&text);
        (SharedString::from(text), width)
    });
    let available = width - N.saturating_sub(1) as f32 * logical::SPACE_MICRO;
    let sides = (N.max(1) * 2) as f32;
    let total = |items: &[(SharedString, f32); N]| items.iter().map(|i| i.1).sum::<f32>();
    if total(&labels) + sides * logical::SPACE_TIGHT > available {
        for ((label, _, keep), slot) in items.into_iter().zip(&mut labels) {
            if !keep {
                *slot = (label.into(), measure(label));
            }
        }
    }
    let pad = ((available - total(&labels)) / sides).clamp(logical::SPACE_S1, logical::SPACE_S4);
    let natural = labels.each_ref().map(|(_, width)| width + pad * 2.);
    let slots = fit_action_widths(natural, available);
    for (label, slot) in labels.iter_mut().zip(slots) {
        label.1 = slot;
    }
    labels
}

/// The final flag on each item keeps a priority count visible on a narrow strip.
pub fn counted_tabs<T: Copy + Eq + 'static, const N: usize>(
    viewport: &TabViewport,
    id: &'static str,
    items: [(T, &'static str, usize, bool); N],
    selected: T,
    width: f32,
    window: &Window,
    cx: &App,
    select: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Div {
    let mut style = window.text_style();
    style.font_weight = FontWeight::MEDIUM;
    let scale = f32::from(window.rem_size()) / 16.;
    let labels = counted_labels(
        items.map(|(_, label, count, keep)| (label, count, keep)),
        width,
        |text| (line_width(text, TEXT_BODY.size * scale, &style, window) / scale).ceil(),
    );
    let tabs = std::array::from_fn::<_, N, _>(|index| Tab {
        value: items[index].0,
        label: labels[index].0.clone(),
        width: labels[index].1,
    });
    let minimum = N as f32 * f32::from(CONTROL_MIN_TARGET)
        + N.saturating_sub(1) as f32 * logical::SPACE_MICRO;
    let (strip, _) = viewport.measured(
        id,
        tabs,
        selected,
        width,
        logical::SPACE_MICRO,
        window,
        cx,
        select,
    );
    if width < minimum {
        return div().w(units(width.max(0.))).min_w_0().child(
            strip
                .id(id)
                .overflow_x_scroll()
                .track_scroll(viewport.handle()),
        );
    }
    strip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmented_tabs_preserve_label_widths_or_use_the_menu() {
        let widths = [44., 64., 91., 48., 72., 52.];
        let edge = widths.iter().sum::<f32>();
        assert!(fill_slots(widths, edge - 0.01).is_none());
        assert_eq!(fill_slots(widths, edge), Some(widths));
        for available in [390., 512., 622.5] {
            let filled = fill_slots(widths, available).unwrap();
            assert!((filled.iter().sum::<f32>() - available).abs() < 0.001);
            for (slot, minimum) in filled.into_iter().zip(widths) {
                assert!(slot >= minimum);
                assert!((slot - minimum - (available - edge) / 6.).abs() < 0.001);
            }
        }
    }

    #[test]
    fn short_text_reserves_the_rendered_minimum() {
        assert_eq!(tab_width(1.), f32::from(BUTTON_LARGE));
        assert_eq!(tab_width(48.), 48. + 2. * logical::SPACE_S4);
    }

    #[test]
    fn scrollable_tabs_spend_padding_before_clipping_a_label() {
        let natural = [1., 16., 72., 92.].map(tab_width);
        let extent = natural.iter().sum::<f32>();
        assert_eq!(fit_tab_padding(natural, extent), natural);
        let fitted = fit_tab_padding(natural, extent - 23.);
        assert!((fitted.iter().sum::<f32>() - (extent - 23.)).abs() < 0.001);
        assert_eq!(fitted[0], f32::from(BUTTON_LARGE));
        let tight = fit_tab_padding(natural, 90.);
        assert_eq!(tight, [44., 44., 88., 108.]);
        assert!(tight.iter().sum::<f32>() > 90.);
        assert_eq!(fit_tab_padding([44.; 2], 50.), [44.; 2]);
    }

    #[test]
    fn six_tabs_share_fractional_overflow_without_a_jump() {
        let natural = [51., 84., 58., 29., 79., 40.].map(tab_width);
        let extent = natural.iter().sum::<f32>();
        let mut previous = natural;
        for overflow in [0.1, 0.2, 0.3, 0.4, 0.5] {
            let viewport = extent - overflow;
            let slots = fit_tab_padding(natural, viewport);
            assert!((slots.iter().sum::<f32>() - viewport).abs() < 0.001);
            for (before, after) in previous.into_iter().zip(slots) {
                assert!((0. ..=0.1).contains(&(before - after)));
                assert!(after >= f32::from(BUTTON_LARGE));
            }
            previous = slots;
        }
    }

    #[test]
    fn narrow_tabs_keep_priority_counts_and_budget_for_separators() {
        let items = [("All", 3000, false), ("Updates", 1500, true)];
        let measure = |s: &str| s.len() as f32 * 6.;
        let full = counted_labels(items, 146., measure);
        assert_eq!(full[0].0.as_ref(), "All 3000");
        let narrow = counted_labels(items, 145., measure);
        assert_eq!(narrow[0].0.as_ref(), "All");
        assert_eq!(narrow[1].0.as_ref(), "Updates 1500");
        assert_eq!(narrow[0].1 + narrow[1].1 + logical::SPACE_MICRO, 145.);
    }

    #[test]
    fn compressed_filters_share_the_budget_after_optional_counts_leave() {
        let items = [
            ("All", 1024, false),
            ("Enabled", 812, false),
            ("Disabled", 212, false),
            ("Updates available", 321, true),
        ];
        let labels = counted_labels(items, 240., |text| text.len() as f32 * 8.);
        assert_eq!(labels[0].0.as_ref(), "All");
        assert_eq!(labels[0].1, 32.);
        assert_eq!(labels[1].1, 64.);
        assert_eq!(labels[2].1, labels[3].1);
        assert_eq!(labels[3].0.as_ref(), "Updates available 321");
        let total = labels.iter().map(|(_, width)| width).sum::<f32>();
        assert_eq!(total + 3. * logical::SPACE_MICRO, 240.);
    }
}
