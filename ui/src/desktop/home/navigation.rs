use super::*;
use crate::design_system::{Continuous as _, Curve};

impl AppShell {
    pub(super) fn navigation_strip(
        &mut self,
        m: Layout,
        icons: bool,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Div, f32) {
        const PAD: f32 = logical::SPACE_S1;

        let c = self.home.lighting.frame.colors;
        let gap = if compact { 2. } else { 4. };
        let glyph_size = if compact { 16. } else { 18. } * m.scale;
        let glyph_gap = if compact { 6. } else { 8. } * m.scale;
        let height = (m.header - 12.).min(if compact { 40. } else { 46. } * m.scale);
        let font_size = if compact {
            TEXT_BODY.size
        } else {
            TEXT_ACTION.size
        } * m.scale;
        let current = self.current_navigation();
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;

        let mut end = PAD;
        let items = [
            (Route::Home, "nav-home", IconName::House),
            (Route::Instances, "nav-instances", IconName::Package),
            (Route::Resources, "nav-resources", IconName::Search),
            (Route::Multiplayer, "nav-multiplayer", IconName::Server),
        ]
        .map(|(route, key, glyph)| {
            let title = route.title();
            let width = if icons {
                if m.width < 410. { 34. } else { 42. }
            } else {
                let measured =
                    crate::desktop::staging::line_width(title, font_size, &style, window);
                let lead = glyph_size + glyph_gap;
                let pad = if compact { 11. } else { 15. } * m.scale;
                measured.ceil() + lead + pad * 2.
            };
            let left = end;
            end += width + gap;
            (route, key, glyph, title, left, width)
        });
        let total = end - gap + PAD;

        let goal = items
            .iter()
            .find(|item| item.0 == current)
            .map(|item| [item.4, item.5]);
        let marker_frame = self.home.nav.frame(goal, px(PAD), window, cx);

        // Green on paper, paper on night. The canvas is legible ink on both.
        let fill = c.text.blend(c.accent.opacity(c.canvas.l.clamp(0., 1.)));
        let tray = c.floating_surface();
        let marker = div()
            .absolute()
            .top(px(PAD))
            .left(px(marker_frame.left))
            .w(px(marker_frame.width))
            .h(px(height - PAD * 2.))
            .bg(fill)
            .g2(marker_frame.curve);

        let reduced = cx.reduce_motion();
        let buttons = items.map(|(route, key, glyph, title, left, width)| {
            let active = route == current;
            let lift = font_size * inline_label_lift(title);
            // Touch has no persistent hover. Follow the arriving marker, even after a quick tap.
            let arrival = if cfg!(target_os = "android") && active && !reduced {
                let distance = ((marker_frame.left - left).abs() / width).min(1.);
                4. * distance * (1. - distance)
            } else {
                0.
            };
            let button = marker_frame
                .button(key, title, [left, width], active, c, move |mut motion| {
                    if cfg!(target_os = "android") && reduced {
                        motion.icon_depth = 0.;
                        motion.icon_hover = 0.;
                    } else if arrival > 0. {
                        motion.icon_hover = motion.icon_hover.max(arrival);
                    }
                    let depth = motion.icon_depth;
                    let icon = crate::design_system::action_glyph(glyph, px(glyph_size), motion);

                    row()
                        .w(px(width))
                        .h(px(height - PAD * 2.))
                        .justify_center()
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_size(font_size)
                        .child(
                            row()
                                .gap(px(glyph_gap))
                                .relative()
                                .top(px(depth))
                                .child(icon)
                                .when(!icons, |el| {
                                    el.child(div().relative().top(-lift).child(title))
                                }),
                        )
                })
                .layout_scale(((height - PAD * 2.) / 38.).min(1.))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if active && view.home.full {
                        view.expand_home(false, window, cx);
                    } else if route == Route::Resources {
                        view.open_resources(window, cx);
                    } else {
                        view.navigate(route, window, cx);
                    }
                }));

            div().absolute().top(px(PAD)).left(px(left)).child(button)
        });

        let strip = div()
            .relative()
            .flex_none()
            .w(px(total))
            .h(px(height))
            .bg(tray)
            .g2(Curve::Panel)
            .child(marker)
            .children(buttons);
        (strip, total)
    }
}
