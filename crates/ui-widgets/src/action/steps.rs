//! Navigation and confirmation actions for multi-step forms.
use super::*;
use crate::design_system::palette;
use gpui_kit::App;

/// The marker travels in step units. Only completed steps allow navigation.
pub struct Stepper {
    pub span: f32,
    pub position: f32,
    pub current: usize,
    pub compact: bool,
}

impl Stepper {
    pub fn render<const N: usize>(
        self,
        id: &'static str,
        labels: [&'static str; N],
        cx: &App,
        bind: impl Fn(usize, Button) -> Button,
    ) -> Div {
        let phone = self.compact;
        let span = self.span;
        let position = self.position.clamp(0., N.saturating_sub(1) as f32);
        let c = palette(cx);
        let track = c.track();

        let slot = px((span / N.max(1) as f32).min(if phone { 80. } else { 90. }));
        let track_width = if phone {
            span
        } else {
            span.min(f32::from(METRIC_FADE_LAUNCH_SIDE))
        };
        let distance = (px(track_width) - slot) * position / N.saturating_sub(1).max(1) as f32;
        let radius = if phone { 7.5 } else { 13. };
        let dot_size = if phone { 6. } else { 10. };
        let line = div()
            .absolute()
            .left(ui_length(slot * 0.5))
            .right(ui_length(slot * 0.5))
            .top(ui_length(px(if phone { 13. } else { 19. })))
            .h(ui_length(if phone { STROKE_DIVIDER } else { STROKE_FOCUS }))
            .bg(track)
            .child(div().h_full().w(ui_length(distance)).bg(c.accent));

        // The moving marker is painted above the line but owns no pointer handlers.
        let marker = row()
            .absolute()
            .left(ui_length(slot * 0.5 + distance - px(radius)))
            .top(ui_length(px(if phone { 6.5 } else { 7. })))
            .justify_center()
            .size(ui_length(px(radius * 2.)))
            .rounded_full()
            .bg(c.surface_selected)
            .child(
                div()
                    .size(ui_length(px(dot_size)))
                    .rounded_full()
                    .bg(c.accent),
            );

        div()
            .relative()
            .size_full()
            .flex()
            .justify_between()
            .items_start()
            .child(line)
            .children(labels.into_iter().enumerate().map(|(index, label)| {
                let current = index == self.current;
                let done = index < self.current;
                let intensity = (1. - (position - index as f32).abs()).max(0.);
                let ink = c.text_muted.blend(c.text.opacity(intensity));
                let fill = if position >= index as f32 {
                    c.accent
                } else {
                    track
                };
                let button = Button::animated((id, index), label, 150, move |f| {
                    let dot = row()
                        .justify_center()
                        .size(ui_length(ICON_MEDIUM))
                        .rounded_full()
                        .bg(c.canvas.blend(c.surface_selected.opacity(f.hover)))
                        .child(div().size(ui_length(px(dot_size))).rounded_full().bg(fill));

                    div()
                        .w(ui_length(slot))
                        .h(ui_length(if phone {
                            CONTROL_TOUCH_MIN_TARGET
                        } else {
                            METRIC_ACCOUNT_TILE
                        }))
                        .flex()
                        .flex_col()
                        .items_center()
                        .text_color(ink.blend(c.text.opacity(f.tint)))
                        .child(
                            row()
                                .justify_center()
                                .h(ui_length(if phone {
                                    METRIC_SECTION_LABEL
                                } else {
                                    METRIC_SECTION_HEADER
                                }))
                                .child(dot),
                        )
                        .child(
                            TEXT_BODY
                                .label(div(), label)
                                .when(current, |el| el.font_weight(FontWeight::SEMIBOLD)),
                        )
                })
                .selected_in_content(current)
                .focus_curve(Curve::Control)
                .state(ButtonState::disabled_if(!current && !done));

                if done { bind(index, button) } else { button }
            }))
            .child(marker)
    }
}
