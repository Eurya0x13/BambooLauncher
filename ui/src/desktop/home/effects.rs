//! Motion lives inside fixed rectangles so hit testing never depends on a transform.
use super::*;
use crate::design_system::{Continuous, Curve};
use crate::design_system::{control_glyph, settle_offset, spring_phase, spring_progress};
use gpui_kit::{PathBuilder, Transformation, canvas, radians, size};

mod glyph;
pub(in crate::desktop) use glyph::glyph;

pub(in crate::desktop) const LINK_MS: u64 = 340;

pub(in crate::desktop) fn link_face(
    f: crate::design_system::ButtonMotion,
    colors: crate::design_system::tokens::Palette,
    label: Option<SharedString>,
    phone_scale: Option<f32>,
    inset: Pixels,
) -> Div {
    let side = phone_scale.map_or(19., |s| 14. * s);

    row()
        .relative()
        .top(px(f.depth))
        .gap(px(phone_scale.map_or(10., |s| 4. * s)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.text.blend(colors.accent.opacity(f.tint)))
        .children(label.map(|text| div().min_w_0().truncate().child(text)))
        .child(
            div()
                .relative()
                .flex_none()
                .left(px(2. * f.hover))
                .top(px(-2. * f.hover))
                .child(glyph(IconName::ArrowUpRight, side, 0., 1. - f.depth * 0.12)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .bottom(inset)
                .h(STROKE_DIVIDER)
                .w(gpui_kit::relative(f.hover))
                .bg(colors.accent),
        )
}

pub(super) fn spring(t: f32) -> f32 {
    1. - settle_offset(t.clamp(0., 1.))
}

pub(super) fn sign(start: Option<Instant>, window: &Window, cx: &App) -> (f32, f32) {
    let Some(start) = start else { return (1., 1.) };
    let ms = start.elapsed().as_secs_f32() * 1000.;
    let (badge, delay, stroke) = if cfg!(target_os = "android") {
        (460., 120., 420.)
    } else {
        (200., 52., 180.)
    };
    if cx.reduce_motion() || ms >= delay + stroke {
        return (1., 1.);
    }

    window.request_animation_frame();
    (spring(ms / badge), spring_progress((ms - delay) / stroke))
}

pub(super) fn check(side: f32, amount: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if amount <= 0. {
                return;
            }

            let xy = |x: f32, y: f32| bounds.origin + point(px(side * x), px(side * y));
            let mut path = PathBuilder::stroke(px(side * 0.13));
            let a = (amount * 3.).min(1.);
            let b = (amount * 1.5 - 0.5).max(0.);
            path.move_to(xy(0.11, 0.49));
            path.line_to(xy(0.11 + 0.26 * a, 0.49 + 0.26 * a));
            if b > 0. {
                path.line_to(xy(0.37 + 0.52 * b, 0.75 - 0.52 * b));
            }

            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .size(px(side))
}

/// The split launch button shares one moving shadow; both hit regions stay put.
pub(super) fn primary(f: crate::design_system::ButtonMotion, light: material::LightFrame) -> Div {
    use gpui_kit::{linear_color_stop, linear_gradient};
    let over = f.hover;
    let down = f.depth;
    let night = light.amount;
    // Only pressing compresses the solid edge. Hover lifts the whole face.
    let edge = 2. - down;
    let ink = light.ink;
    let shade = 1. - down.clamp(0., 1.);
    let blend = |day: f32, dusk: f32, end: f32| {
        let start = day + (dusk - day) * night;
        start + (end - start) * over
    };
    let hover = Hsla::from(gpui_kit::rgb(0x003324)).blend(ink.shadow.opacity(night));

    div()
        .relative()
        .top(px(offset(f)))
        .child(
            div()
                .absolute()
                .inset_0()
                .top(px(edge))
                .bottom(px(-edge))
                .bg(ink.edge)
                .g2(Curve::Control),
        )
        .bg(linear_gradient(
            ink.angle,
            linear_color_stop(ink.start, 0.05),
            linear_color_stop(ink.end, 0.8),
        ))
        .g2(Curve::Control)
        .rounded(RADIUS_MD)
        .shadow(vec![
            shadow(
                ink.shadow
                    .blend(hover.opacity(over))
                    .opacity(blend(0.31, 0.46, 0.29) * shade),
                blend(4., 6., 13.),
                blend(10., 18., 24.),
                blend(-5., -7., -9.),
            ),
            shadow(
                ink.deep.opacity(blend(0.44, 0.4, 0.) * shade),
                blend(13., 12., 0.),
                blend(26., 24., 0.),
                blend(-16., -12., 0.),
            ),
        ])
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(8.))
                .right(px(8.))
                .h(STROKE_DIVIDER)
                .bg(gpui_kit::white().opacity(0.22 + 0.09 * night)),
        )
}

pub(super) fn offset(f: crate::design_system::ButtonMotion) -> f32 {
    -2. * f.hover * (1. - f.depth) + f.depth
}

/// A quiet terraced base echoes the silhouettes of the rendered recent islands.
pub(super) fn empty_island(ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let side = bounds.size.width.min(bounds.size.height);
            let center = bounds.center();
            let project = |x: f32, y: f32, z: f32| {
                center + point(side * (x - y) * 0.5, side * ((x + y) * 0.24 - z + 0.15))
            };
            let mut face = |points: [_; 4], opacity| {
                let mut path = PathBuilder::fill();
                path.move_to(points[0]);
                for corner in &points[1..] {
                    path.line_to(*corner);
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink.opacity(opacity));
                }
            };
            let mut block = |x, y, w, bottom, top| {
                let a = project(x, y, top);
                let b = project(x + w, y, top);
                let c = project(x + w, y + w, top);
                let d = project(x, y + w, top);
                let low = project(x + w, y + w, bottom);
                face([a, b, c, d], 0.10);
                face([d, c, low, project(x, y + w, bottom)], 0.17);
                face([c, b, project(x + w, y, bottom), low], 0.23);
            };
            block(-0.38, -0.38, 0.76, 0., 0.10);
            block(-0.29, -0.27, 0.35, 0.10, 0.22);
            block(-0.22, -0.21, 0.16, 0.22, 0.35);
        },
    )
    .size_full()
}

/// Two gradients meet at the moving specular highlight. The caller clips it.
pub(in crate::desktop) fn shine(ms: f32) -> impl IntoElement {
    use gpui_kit::{linear_color_stop, linear_gradient};

    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.request_animation_frame();
            let x = -1.28 + 2.48 * spring_phase(ms / 730.);
            let w = bounds.size.width;
            let h = bounds.size.height;
            let tilt = h * 0.1434;
            let glow = Hsla::from(gpui_kit::rgb(0xeaffee)).opacity(0.17);
            let clear = glow.opacity(0.);
            let origin = bounds.origin;

            for (start, a, b) in [(0.22, clear, glow), (0.46, glow, clear)] {
                let left = w * (x + start);
                let right = left + w * 0.24;
                let mut path = PathBuilder::fill();
                path.move_to(origin + point(left + tilt, px(0.)));
                path.line_to(origin + point(right + tilt, px(0.)));
                path.line_to(origin + point(right - tilt, h));
                path.line_to(origin + point(left - tilt, h));
                path.close();

                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        linear_gradient(
                            106.,
                            linear_color_stop(a, 0.15),
                            linear_color_stop(b, 0.85),
                        ),
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub(super) fn play(
    f: crate::design_system::ButtonMotion,
    accent: Hsla,
    phone_scale: Option<f32>,
) -> impl IntoElement {
    let (x, opacity) = match f.entered {
        Some(ms) if ms < 176. => {
            let t = spring_progress(ms / 176.);
            (6. * t, 1. - t * 0.45)
        }
        Some(ms) if ms < 440. => {
            let t = spring_progress((ms - 176.) / 264.);
            (6. - t * 3., 0.55 + 0.45 * t)
        }
        _ => (3. * f.hover, 1.),
    };

    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (width, height) =
                phone_scale.map_or((16. * 20. / 22., 20. * 20. / 22.), |s| (12.5 * s, 13. * s));
            let scale = 1. - f.depth * 0.17;
            let shift = x + (5. - x) * f.depth;
            let at = |a: f32, b: f32| {
                bounds.center() + point(px(a * width * scale + shift), px(b * height * scale))
            };
            let face = window.text_style().color;
            let mut paint = |point: f32, color: Hsla| {
                let mut path = PathBuilder::fill();
                path.move_to(at(-0.5, -0.5));
                path.line_to(at(point, 0.));
                path.line_to(at(-0.5, 0.5));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color.opacity(opacity));
                }
            };
            paint(0.5, face);
            let (notch, tint) = if phone_scale.is_some() {
                (-0.18, 0.28)
            } else {
                (-0.0625, 0.38)
            };
            paint(notch, accent.opacity(tint * (1. - f.hover)));
        },
    )
    .w(px(phone_scale.map_or(20., |s| 16. * s)))
    .h(px(phone_scale.map_or(22., |s| 16. * s)))
}

pub(in crate::desktop) fn panel_shadow(cx: &App) -> Vec<BoxShadow> {
    let color = |v| Hsla::from(gpui_kit::rgb(v));
    if night(cx) {
        vec![
            shadow(color(0).opacity(0.47), 8., 14., -6.),
            shadow(color(0).opacity(0.87), 28., 64., -16.),
        ]
    } else {
        vec![
            shadow(color(0x112e23).opacity(0.16), 6., 14., -6.),
            shadow(color(0x11332e).opacity(0.25), 26., 60., -16.),
        ]
    }
}

/// One pressing face for launch, create and save. Keep its outer hit box fixed.
pub(in crate::desktop) fn action(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    compact: bool,
    enabled: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);
    let frame = material::LightFrame::new(c, night(cx));

    Button::animated(id, title, 320, move |f| {
        let surface = if enabled {
            primary(f, frame)
        } else {
            div().bg(c.surface_disabled).g2(Curve::Control)
        };
        let color = if enabled {
            c.on_accent
        } else {
            c.text_disabled
        };

        row()
            .relative()
            .justify_center()
            .h(if compact {
                BUTTON_MEDIUM
            } else {
                METRIC_SECTION_HEADER
            })
            .px(if compact { SPACE_COMPACT } else { SPACE_S4 })
            .gap(if compact { SPACE_TIGHT } else { SPACE_S2 })
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(div().absolute().inset_0().child(surface.size_full()))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .top(px(offset(f)))
                    .overflow_hidden()
                    .when_some(f.entered.filter(|ms| *ms < 730.), |el, ms| {
                        el.child(shine(ms))
                    }),
            )
            .child(
                row()
                    .relative()
                    .top(px(offset(f)))
                    .gap(if compact { SPACE_S1 } else { SPACE_S2 })
                    .child(glyph(icon, 18., 0., 1. - 0.12 * f.depth))
                    .child(title),
            )
    })
    .state(ButtonState::disabled_if(!enabled))
}
