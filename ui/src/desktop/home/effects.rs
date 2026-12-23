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
    dropdown: bool,
    inset: Pixels,
) -> Div {
    let (icon, side, dx, dy) = if dropdown {
        (IconName::ChevronDown, 16., 0., 2.)
    } else {
        (IconName::ArrowUpRight, 19., 2., -2.)
    };

    row()
        .relative()
        .top(px(f.depth))
        .gap(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.text.blend(colors.accent.opacity(f.tint)))
        .children(label.map(|text| div().min_w_0().truncate().child(text)))
        .child(
            div()
                .relative()
                .flex_none()
                .left(px(dx * f.hover))
                .top(px(dy * f.hover))
                .child(glyph(icon, side, 0., 1. - f.depth * 0.12)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .bottom(inset)
                .h(px(1.))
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
    if cx.reduce_motion() || ms >= 540. {
        return (1., 1.);
    }

    window.request_animation_frame();
    (spring(ms / 460.), spring_progress((ms - 120.) / 420.))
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
        .rounded(px(8.))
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
                .h(px(1.))
                .bg(gpui_kit::white().opacity(0.22 + 0.09 * night)),
        )
}

pub(super) fn offset(f: crate::design_system::ButtonMotion) -> f32 {
    -2. * f.hover * (1. - f.depth) + f.depth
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

pub(super) fn play(f: crate::design_system::ButtonMotion, accent: Hsla) -> impl IntoElement {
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
            let scale = (1. - f.depth * 0.17) * 20. / 22.;
            let shift = x + (5. - x) * f.depth;
            let at = |a: f32, b: f32| {
                bounds.center() + point(px((a - 11.) * scale + shift), px((b - 12.) * scale))
            };
            let face = window.text_style().color;
            let mut paint = |point: f32, color: Hsla| {
                let mut path = PathBuilder::fill();
                path.move_to(at(3., 2.));
                path.line_to(at(point, 12.));
                path.line_to(at(3., 22.));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color.opacity(opacity));
                }
            };
            paint(19., face);
            paint(10., accent.opacity(0.38 * (1. - f.hover)));
        },
    )
    .w(px(20.))
    .h(px(22.))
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
            .h(px(if compact { 36. } else { 41. }))
            .px(px(if compact { 10. } else { 18. }))
            .gap(px(if compact { 6. } else { 9. }))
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
                    .gap(px(if compact { 5. } else { 9. }))
                    .child(glyph(icon, 18., 0., 1. - 0.12 * f.depth))
                    .child(title),
            )
    })
    .state(ButtonState::disabled_if(!enabled))
}
