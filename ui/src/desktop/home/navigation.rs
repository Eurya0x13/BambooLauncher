use super::*;
use crate::design_system::{Continuous as _, Curve};

#[derive(Clone, Copy)]
pub(super) struct Ink([Spring; 2]);

impl Ink {
    fn sample(self, now: Instant) -> [f32; 2] {
        self.0.map(|track| track.position(now))
    }

    fn goal(self) -> [f32; 2] {
        self.0.map(Spring::target)
    }

    fn change(last: Option<Self>, goal: [f32; 2], now: Instant, snap: bool) -> Self {
        if let Some(last) = last
            && !snap
        {
            return Self(std::array::from_fn(|i| {
                let duration = Duration::from_millis([420, 340][i]);
                last.0[i].aim(goal[i], now, duration)
            }));
        }
        Self(goal.map(|value| Spring::rest(value, now)))
    }
}

impl AppShell {
    pub(super) fn navigation_strip(
        &mut self,
        m: Layout,
        icons: bool,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Div, f32) {
        const PAD: f32 = 4.;

        let c = self.home.lighting.frame.colors;
        let gap = if compact { 2. } else { 4. };
        let glyphs = icons || m.width >= 1360. * m.scale;
        let height = (m.header - 12.).min(if compact { 40. } else { 46. } * m.scale);
        let font_size = if compact { 14. } else { 15. } * m.scale;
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
                let run = [style.to_run(title.len())];
                let text = window
                    .text_system()
                    .layout_line(title, px(font_size), &run, None);
                let lead = if glyphs { 26. * m.scale } else { 0. };
                let pad = if compact { 11. } else { 15. } * m.scale;
                f32::from(text.width).ceil() + lead + pad * 2.
            };
            let left = end;
            end += width + gap;
            (route, key, glyph, title, left, width)
        });
        let total = end - gap + PAD;

        let now = Instant::now();
        // Settings and accounts have no tab. Fold the marker where it stands.
        let goal = items
            .iter()
            .find(|item| item.0 == current)
            .map(|item| [item.4, item.5])
            .unwrap_or_else(|| {
                let [left, width] = self.home.nav.map_or([0.; 2], Ink::goal);
                [left + width * 0.5, 0.]
            });
        let ink = Ink::change(self.home.nav, goal, now, cx.reduce_motion());
        self.home.nav = Some(ink);
        let [mark, span] = ink.sample(now);
        if ink.0.iter().any(|track| track.moving(now)) {
            window.request_animation_frame();
        }

        // Green on paper, paper on night. The canvas is legible ink on both.
        let fill = c.text.blend(c.accent.opacity(c.canvas.l.clamp(0., 1.)));
        let tray = c
            .surface
            .blend(c.surface_hover.opacity(c.canvas.l.clamp(0., 1.)));
        let marker = div()
            .absolute()
            .top(px(PAD))
            .left(px(mark))
            .w(px(span.max(0.)))
            .h(px(height - PAD * 2.))
            .bg(fill)
            .g2(Curve::Control);

        let buttons = items.map(|(route, key, glyph, title, left, width)| {
            let active = route == current;
            // Labels change polarity only as far as the marker covers them.
            let shared = (mark + span).min(left + width) - mark.max(left);
            let cover = (shared / width).clamp(0., 1.);

            let button = Button::animated(key, title, 340, move |f| {
                let rest = c.text_muted.blend(c.text.opacity(f.tint));

                row()
                    .w(px(width))
                    .h(px(height - PAD * 2.))
                    .justify_center()
                    .bg(c.surface_hover.opacity(f.hover * (1. - cover)))
                    .g2(Curve::Control)
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_size(px(font_size))
                    .text_color(rest.blend(c.canvas.opacity(cover)))
                    .child(
                        row()
                            .gap(px(8. * m.scale))
                            .relative()
                            .top(px(f.depth))
                            .when(glyphs, |el| {
                                let scale = 1. - 0.14 * f.depth;
                                el.child(effects::glyph(glyph, 18., 0., scale))
                            })
                            .when(!icons, |el| el.child(title)),
                    )
            })
            .layout_scale(((height - PAD * 2.) / 38.).min(1.))
            .selected_in_content(active)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn retarget_preserves_position_and_width() {
        let start = Instant::now();
        let home = Ink::change(None, [0., 38.], start, false);
        let last = Ink::change(Some(home), [220., 68.], start, false);
        let mid = start + Duration::from_millis(97);
        let current = last.sample(mid);
        assert!(current[0] > 0. && current[0] < 220.);
        assert!(current[1] > 38. && current[1] < 68.);
        let target = [75., 38.];
        let next = Ink::change(Some(last), target, mid, false);
        assert_eq!(next.sample(mid), current);
        assert_eq!(next.sample(mid + Duration::from_millis(420)), target);
        assert_eq!(
            Ink::change(Some(last), target, mid, true).sample(mid),
            target
        );
    }
}
