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

#[derive(Debug, PartialEq)]
enum Lane {
    Done,
    Working(Option<f32>),
    Future,
}

fn lane(index: i32, plan: i32, done: i32, completed: i32, total: i32) -> Lane {
    if plan <= 0 {
        return Lane::Working(None);
    }
    match index.cmp(&done) {
        std::cmp::Ordering::Less => Lane::Done,
        std::cmp::Ordering::Equal => Lane::Working(fraction(completed, total)),
        std::cmp::Ordering::Greater => Lane::Future,
    }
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

    fn progress_bar(&self, colors: Palette) -> impl gpui_kit::IntoElement {
        let p = &self.progress;
        let track = px(self.track);
        let mut bar = row()
            .id("startup-overall")
            .w_full()
            .gap(SPACE_S1)
            .h(track)
            .role(Role::ProgressIndicator)
            .aria_label(self.overall.clone());
        if p.plan > 0 {
            bar = bar
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(f64::from(p.plan))
                .aria_numeric_value(f64::from(p.milestones));
        }

        // Before the JVM reports the plan there is only one indeterminate track.
        for i in 0..p.plan.max(1) {
            let state = lane(i, p.plan, p.milestones, p.completed, p.total);
            // G2 snapshots the fill when the shape is constructed.
            let background = if state == Lane::Done {
                colors.accent
            } else {
                colors.surface_pressed
            };
            let segment = div()
                .flex_1()
                .relative()
                .h(track)
                .bg(background)
                .overflow_hidden()
                .g2(Curve::Pill);
            if let Lane::Working(value) = state {
                let key = ((p.stage as u64) << 32) | p.total as u32 as u64;
                let id = ("startup-stage", key as usize);
                let mut stage = segment
                    .id(id)
                    .role(Role::ProgressIndicator)
                    .aria_label(self.detail.clone());
                if let Some(percent) = value {
                    stage = stage
                        .aria_min_numeric_value(0.)
                        .aria_max_numeric_value(100.)
                        .aria_numeric_value(f64::from(percent) * 100.)
                        .child(progress_fill(id.into(), percent, colors.accent));
                } else {
                    stage = stage.child(progress_sweep("startup-wait", colors.accent));
                }
                bar = bar.child(stage);
            } else {
                bar = bar.child(segment);
            }
        }
        bar
    }

    pub fn render(&self, window: &Window, cx: &App) -> Div {
        let colors = self.colors(cx);
        let p = &self.progress;
        let [left, top, right, bottom] = insets(p.safe, window.scale_factor(), self.padding);
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - left - right).max(1.);
        let height = (f32::from(viewport.height) - top - bottom).max(1.);
        let scale = f32::from(window.rem_size()) / 16.;
        let factor = scale.clamp(1., 1.25);
        let text_scale = factor / scale;
        let panel_width = (width * 0.54)
            .clamp(
                f32::from(LAYOUT_ALERT_WIDTH),
                f32::from(LAYOUT_DIALOG_WIDTH),
            )
            .min(width);
        let compact = height < f32::from(TEXT_HERO.line_height) * 6. * factor;
        let mark = if luminance(colors.canvas) < 0.3 {
            "desktop/bamboo-dark.png"
        } else {
            "desktop/bamboo-light.png"
        };
        let side = (height * 0.22)
            .min(width * 0.22)
            .clamp(logical::METRIC_BRAND_MARK, logical::METRIC_BRAND_MARK * 2.);
        let shift = if !cx.reduce_motion() && window.is_visible() && window.is_window_active() {
            window.request_animation_frame();
            side * sway(self.start.elapsed().as_secs_f32())
        } else {
            0.
        };
        let logo = img(mark)
            .flex_none()
            .size(px(side))
            .relative()
            .left(px(shift));
        let title_size = (height * 0.085)
            .min(width * 0.085)
            .clamp(f32::from(TEXT_CARD_TITLE.size), f32::from(TEXT_HERO.size));
        let title = TEXT_HERO.label_scaled(
            div().flex_none().whitespace_nowrap(),
            self.title.clone(),
            title_size / (scale * f32::from(TEXT_HERO.size)),
        );
        let brand = if compact {
            row().justify_center()
        } else {
            column().items_center().gap(SPACE_S2)
        }
        .child(logo)
        .child(title);

        let status = row()
            .w_full()
            .gap(SPACE_S2)
            .child(TEXT_ACTION.label_scaled(
                div().min_w_0().truncate(),
                p.label.clone(),
                text_scale,
            ))
            .child(TEXT_ACTION.label_scaled(
                div().flex_none().text_color(colors.accent),
                p.count.clone(),
                text_scale,
            ))
            .child(div().flex_1())
            .child(TEXT_LABEL.label_scaled(
                div().flex_none().text_color(colors.text_muted),
                p.stages.clone(),
                text_scale,
            ));
        let progress = column()
            .w(px(panel_width))
            .gap(SPACE_S2)
            .child(status)
            .child(self.progress_bar(colors));
        let center = column()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(if compact { SPACE_S3 } else { SPACE_S8 })
            .child(brand)
            .child(progress);

        let footer = column()
            .w_full()
            .flex_none()
            .gap(SPACE_MICRO)
            .text_center()
            .text_color(colors.text_muted)
            .child(TEXT_CAPTION.label_scaled(div(), self.copyright.clone(), text_scale))
            .child(TEXT_CAPTION.label_scaled(div(), self.affiliation.clone(), text_scale));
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
    fn only_current_milestone_uses_the_stage_reading() {
        assert_eq!(lane(0, 0, 1, 0, 0), Lane::Working(None));
        assert_eq!(lane(0, 4, 2, 25, 100), Lane::Done);
        assert_eq!(lane(2, 4, 2, 25, 100), Lane::Working(Some(0.25)));
        assert_eq!(lane(3, 4, 2, 25, 100), Lane::Future);
        assert_eq!(lane(3, 4, 3, 0, 0), Lane::Working(None));
        assert_eq!(lane(3, 4, 4, 0, 0), Lane::Done);
    }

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
