use super::*;
use bamboo_ui_home::recent::Skyline;

const PAD: f32 = logical::SPACE_S1;

pub(super) fn height(m: Layout) -> f32 {
    if m.phone {
        m.header.min(logical::METRIC_NAVIGATION_TOUCH_HEIGHT)
    } else {
        (m.header - logical::SPACE_S3).min(f32::from(BUTTON_MEDIUM) * m.scale + PAD * 2.)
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
        let gap = if m.phone { logical::SPACE_MICRO } else { PAD };
        let glyph_size = logical::ICON_INLINE * m.scale;
        let glyph_gap = logical::SPACE_S2 * m.scale;
        let button = f32::from(BUTTON_MEDIUM);
        let height = height(m);
        let font_size = TEXT_ACTION.size * m.scale;
        let names_only = compact && !icons && !m.phone;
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
                if m.width < BREAKPOINT_TOPBAR_NARROW {
                    logical::METRIC_NAVIGATION_NARROW_CELL
                } else {
                    (MEASURE_NAVIGATION - PAD * 2. - logical::SPACE_MICRO * 3.) / 4.
                }
            } else {
                let measured =
                    crate::desktop::staging::line_width(title, font_size, &style, window);
                let lead = if names_only {
                    0.
                } else {
                    glyph_size + glyph_gap
                };
                let pad = if compact {
                    logical::SPACE_S3
                } else {
                    logical::SPACE_S5
                } * m.scale;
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

        // Match text to the part of the moving marker underneath it, including on reversals.
        let night = self.appearance.night(window);
        let fill = if night {
            c.accent
        } else {
            c.floating_surface()
        };
        let rest = if night {
            material::landscape_label(c.text, RECENT_SKY[3])
        } else {
            material::landscape_label(c.on_accent, RECENT_SELECTED_DAY[m.phone as usize])
        };
        let palette = Palette {
            text: rest,
            text_muted: rest,
            canvas: if night { c.on_accent } else { c.accent },
            surface_hover: rest.opacity(0.12),
            ..c
        };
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
                .button(
                    key,
                    title,
                    [left, width],
                    active,
                    palette,
                    move |mut motion| {
                        if cfg!(target_os = "android") && reduced {
                            motion.icon_depth = 0.;
                            motion.icon_hover = 0.;
                        } else if arrival > 0. {
                            motion.icon_hover = motion.icon_hover.max(arrival);
                        }
                        let depth = motion.icon_depth;
                        let icon =
                            crate::design_system::action_glyph(glyph, px(glyph_size), motion);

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
                                    .when(!names_only, |el| el.child(icon))
                                    .when(!icons, |el| {
                                        el.child(div().relative().top(-lift).child(title))
                                    }),
                            )
                    },
                )
                .layout_scale(((height - PAD * 2.) / button).min(1.))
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

        let ink = if self.route == Route::Home && self.home.selection.moving() {
            self.home_current()
                .map_or(1., |v| self.home.selection.pose(v.id).ink)
        } else {
            1.
        };

        let strip = div()
            .relative()
            .flex_none()
            .w(px(total))
            .h(px(height))
            .child(Skyline {
                scene: self.selected_landscape(cx).into(),
                night,
                phone: m.phone,
                ink,
            })
            .child(marker)
            .children(buttons);
        (strip, total)
    }
}
