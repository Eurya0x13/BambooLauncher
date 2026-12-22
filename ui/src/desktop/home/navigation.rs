use super::*;
#[derive(Clone, Copy)]
pub(super) struct Ink([Spring; 2]);

impl Ink {
    fn sample(self, now: Instant) -> [f32; 2] {
        self.0.map(|track| track.position(now))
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
        let c = self.home.lighting.frame.colors;
        let gap = if compact {
            7.
        } else {
            (m.width * 0.028).clamp(20., 46.)
        };
        let font_size = if compact { 14. } else { 15. } * m.scale;
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let mut nav = row().relative().gap(px(gap)).flex_none();
        let mut x = 0.;
        let mut goal = [0.; 2];

        for (route, key, glyph) in [
            (Route::Home, "nav-home", IconName::House),
            (Route::Instances, "nav-instances", IconName::Package),
            (Route::Resources, "nav-resources", IconName::Search),
            (Route::Multiplayer, "nav-multiplayer", IconName::Server),
        ] {
            let title = route.title();
            let active = route == self.route;
            let width = if icons {
                if m.width < 410. { 30. } else { 36. }
            } else {
                let run = [style.to_run(title.len())];
                let text = window
                    .text_system()
                    .layout_line(title, px(font_size), &run, None);
                let pad = if compact { 10. } else { 8. };
                (f32::from(text.width).ceil() + pad).max(if compact { 44. } else { 38. })
            };

            if active {
                goal = [x, width];
            }
            x += width + gap;

            let button = Button::animated(key, title, 340, move |f| {
                let t = if active { 1. } else { f.tint };
                let weight = if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                };

                row()
                    .relative()
                    .w(px(width))
                    .h(px(m.header - 1.))
                    .justify_center()
                    .font_weight(weight)
                    .text_size(px(font_size))
                    .text_color(c.text_muted.blend(c.accent.opacity(t)))
                    .child(div().relative().top(px(f.depth)).when_else(
                        icons,
                        |e| e.child(effects::glyph(glyph, 18., 0., 1. - 0.14 * f.depth)),
                        |e| e.child(title),
                    ))
                    .when(!active, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(width * (1. - f.hover) * 0.5))
                                .w(px(width * f.hover))
                                .h(px(3.))
                                .bg(c.border_control),
                        )
                    })
            })
            .layout_scale((width / 38.).min(1.))
            .selected_in_content(active)
            .on_click(cx.listener(move |view, _, window, cx| {
                if active && view.home.full {
                    view.expand_home(false, window, cx);
                } else {
                    view.navigate(route, window, cx);
                }
            }));
            nav = nav.child(button);
        }

        let now = Instant::now();
        let ink = Ink::change(self.home.nav, goal, now, cx.reduce_motion());
        self.home.nav = Some(ink);
        let [left, width] = ink.sample(now);
        if ink.0.iter().any(|track| track.moving(now)) {
            window.request_animation_frame();
        }

        let strip = nav.child(
            div()
                .absolute()
                .bottom_0()
                .left(px(left))
                .w(px(width))
                .h(px(3.))
                .bg(c.accent),
        );
        (strip, x - gap)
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
