//! The game Surface owns the frame handoff. This view only projects the latest
//! snapshot sent by its non-focusable sibling window.
#[cfg(target_os = "android")]
use crate::design_system::{
    Continuous as _, Curve, luminance, palette, progress_fill, progress_sweep,
};
use crate::design_system::{spring_phase, tokens::*};
#[cfg(target_os = "android")]
use bamboo_ui_widgets::{column, row};
#[cfg(target_os = "android")]
use gpui_kit::{
    App, Div, Hsla, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, img, px, rgba,
};
#[cfg(target_os = "android")]
use serde::Deserialize;
#[cfg(target_os = "android")]
use std::time::Instant;

#[cfg(target_os = "android")]
#[derive(Deserialize)]
pub(super) struct Startup {
    title: String,
    overall: String,
    detail: String,
    copyright: String,
    affiliation: String,
    colors: Vec<i32>,
    padding: f32,
    track: f32,
    pub progress: Progress,
    #[serde(skip, default = "Instant::now")]
    start: Instant,
}

#[cfg(target_os = "android")]
#[derive(Deserialize)]
pub(super) struct Progress {
    stage: i32,
    completed: i32,
    total: i32,
    milestones: i32,
    plan: i32,
    label: String,
    count: String,
    stages: String,
    // Physical pixels from the startup window, not the game render buffer.
    safe: [i32; 4],
}

fn fraction(value: i32, total: i32) -> Option<f32> {
    (total > 0).then(|| value.clamp(0, total) as f32 / total as f32)
}

fn insets(safe: [i32; 4], density: f32, padding: f32) -> [f32; 4] {
    let [left, top, right, bottom] = safe.map(|n| n.max(0) as f32 / density);
    let gutter = |n: f32| (n + padding).max(logical::SPACE_S4);
    [gutter(left), top, gutter(right), gutter(bottom)]
}

// Same 4.2s cycle and easing as the native launch mark. Translate the center
// of the multicolor sprite around the pivot near its base.
fn sway(seconds: f32) -> f32 {
    let t = (seconds / 4.2).fract();
    let angle = if t < 0.32 {
        6. * spring_phase(t / 0.32)
    } else if t < 0.68 {
        6. - 10. * spring_phase((t - 0.32) / 0.36)
    } else {
        -4. + 4. * spring_phase((t - 0.68) / 0.32)
    };
    0.38 * angle.to_radians().sin()
}

#[cfg(target_os = "android")]
impl Startup {
    fn colors(&self, cx: &App) -> Palette {
        let mut colors = palette(cx);
        // Android ARGB entries are supplied by Appearance::sync_native.
        if self.colors.len() >= 8 {
            let color = |i: usize| Hsla::from(rgba((self.colors[i] as u32).rotate_left(8)));
            colors.canvas = color(0);
            colors.surface = color(1);
            colors.text = color(4);
            colors.text_muted = color(5);
            colors.accent = color(6);
            colors.surface_pressed = color(7);
        }
        colors
    }

    fn bar(&self, overall: bool, colors: Palette) -> impl gpui_kit::IntoElement {
        let p = &self.progress;
        let (key, label, value) = if overall {
            (
                ("startup-overall", p.plan as usize),
                &self.overall,
                fraction(p.milestones, p.plan),
            )
        } else {
            // A stage or denominator change must not animate from the old total.
            let stage = ((p.stage as u64) << 32) | (p.total as u32 as u64);
            (
                ("startup-stage", stage as usize),
                &self.detail,
                fraction(p.completed, p.total),
            )
        };
        let bar = div()
            .id(key)
            .relative()
            .w_full()
            .flex_none()
            .h(px(self.track))
            .bg(colors.surface_pressed)
            .overflow_hidden()
            .g2(Curve::Pill)
            .role(Role::ProgressIndicator)
            .aria_label(label.clone());
        if let Some(fraction) = value {
            bar.aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .aria_numeric_value(f64::from(fraction) * 100.)
                .child(progress_fill(key.into(), fraction, colors.accent))
        } else if !overall {
            bar.child(progress_sweep("startup-wait", colors.accent))
        } else {
            bar
        }
    }

    pub fn render(&self, window: &Window, cx: &App) -> Div {
        let colors = self.colors(cx);
        let p = &self.progress;
        let [left, top, right, bottom] = insets(p.safe, window.scale_factor(), self.padding);
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - left - right).max(1.);
        let height = (f32::from(viewport.height) - top - bottom).max(1.);
        let short = height <= BREAKPOINT_LANDSCAPE_HEIGHT;
        let scale = f32::from(window.rem_size()) / 16.;
        let text_scale = if short {
            scale.min(1.)
        } else {
            scale.min(1.25)
        };
        let panel_width = (width * 0.64)
            .clamp(
                f32::from(LAYOUT_ALERT_WIDTH),
                f32::from(LAYOUT_DIALOG_WIDTH),
            )
            .min(width);
        let wordmark = (width * 0.085)
            .min(height * 0.145)
            .min(logical::METRIC_BRAND_MARK * 2.);
        let title = TEXT_HERO.label_scaled(
            div().text_center().flex_none().whitespace_nowrap(),
            self.title.clone(),
            wordmark / (scale * f32::from(TEXT_HERO.size)),
        );
        let caption = |name: &str, value: &str, ink: Hsla| {
            let text = |text: &str, slot: Div| {
                TEXT_DETAIL.label_scaled(slot, text.to_owned(), text_scale / scale)
            };
            row()
                .w_full()
                .gap(SPACE_S2)
                .child(text(name, div().min_w_0().flex_1()))
                .child(text(value, div().flex_none().text_color(ink)))
        };
        let panel = column()
            .w(px(panel_width))
            .flex_none()
            .gap(SPACE_TIGHT)
            .px(if short { SPACE_S4 } else { SPACE_S5 })
            .py(if short { SPACE_COMPACT } else { SPACE_S4 })
            .bg(colors.surface)
            .g2(Curve::Panel)
            .child(
                caption(&self.overall, &p.stages, colors.accent)
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD),
            )
            .child(self.bar(true, colors))
            .child(caption(&p.label, &p.count, colors.text_muted).mt(if short {
                SPACE_MICRO
            } else {
                SPACE_S2
            }))
            .child(self.bar(false, colors));
        let gap = if short {
            SPACE_TIGHT
        } else {
            px(height / 16.).clamp(SPACE_S4, SPACE_S10)
        };
        let center = column()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(gap)
            .child(title)
            .child(panel);

        let mark = if luminance(colors.canvas) < 0.3 {
            "desktop/bamboo-dark.png"
        } else {
            "desktop/bamboo-light.png"
        };
        let side = (width * 0.08)
            .min(height * 0.16)
            .clamp(logical::METRIC_BRAND_MARK, logical::SPACE_S10 * 2.);
        let shift = if !cx.reduce_motion() && window.is_visible() && window.is_window_active() {
            window.request_animation_frame();
            side * sway(self.start.elapsed().as_secs_f32())
        } else {
            0.
        };
        let notice = column()
            .flex_1()
            .gap(SPACE_S1)
            .child(TEXT_LABEL.label_scaled(div(), self.copyright.clone(), text_scale / scale))
            .child(TEXT_CAPTION.label_scaled(
                div().text_color(colors.text_muted),
                self.affiliation.clone(),
                text_scale / scale,
            ));
        let footer = row()
            .w_full()
            .flex_none()
            .gap(SPACE_S4)
            .items_end()
            .child(notice)
            .child(
                img(mark)
                    .flex_none()
                    .size(px(side))
                    .relative()
                    .left(px(shift)),
            );
        column()
            .size_full()
            .gap(SPACE_S2)
            .overflow_hidden()
            .pl(px(left))
            .pr(px(right))
            .pt(px(top))
            .pb(px(bottom))
            .bg(colors.canvas)
            .text_color(colors.text)
            .child(center)
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_measured_progress_gets_a_percentage() {
        assert_eq!(fraction(0, 0), None);
        assert_eq!(fraction(500, 1000), Some(0.5));
        assert_eq!(fraction(4, 3), Some(1.));
        assert_eq!(fraction(-1, 3), Some(0.));
    }

    #[test]
    fn the_window_inset_is_applied_once_even_with_a_scaled_game_buffer() {
        assert_eq!(insets([60, 21, 0, 42], 3., 12.), [32., 7., 16., 26.]);
    }

    #[test]
    fn mark_repeats_from_rest_without_replaying_intermediate_frames() {
        assert_eq!(sway(0.), 0.);
        assert_eq!(sway(4.2), 0.);
        assert!(sway(4.2 * 0.32) > 0.);
        assert!(sway(4.2 * 0.68) < 0.);
    }
}
