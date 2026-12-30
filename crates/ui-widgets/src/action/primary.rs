//! Solid primary controls and their split layout with one hit box and two activation regions.
use super::*;
use crate::design_system::palette;
use gpui_kit::{App, Hsla, PathBuilder, canvas, point};

/// The fills of a primary action, blended separately while the theme changes.
#[derive(Clone, Copy)]
pub struct ActionInk {
    pub fill: Hsla,
    hover: Hsla,
    pressed: Hsla,
}

impl ActionInk {
    pub fn new(c: Palette) -> Self {
        Self {
            fill: c.accent,
            hover: c.accent_hover,
            pressed: c.accent_pressed,
        }
    }

    pub fn mix(self, to: Self, control: f32) -> Self {
        let mix = |a: Hsla, b: Hsla| a.blend(b.opacity(control));
        Self {
            fill: mix(self.fill, to.fill),
            hover: mix(self.hover, to.hover),
            pressed: mix(self.pressed, to.pressed),
        }
    }
}

const LINK_MS: u64 = 340;

#[derive(Clone, Copy)]
pub enum LinkIcon {
    Leading(IconName),
    Trailing(IconName),
}

/// A text action with an animated underline.
#[derive(Clone, Copy)]
pub struct Link {
    pub size: Pixels,
    height: Pixels,
    icon: Pixels,
    gap: Pixels,
    pad: Pixels,
    icon_only: bool,
    style: &'static TextStyle,
}

impl Link {
    pub fn standard(phone: bool, scale: f32) -> Self {
        let text = if phone { &TEXT_BODY } else { &TEXT_ACTION };
        Self {
            size: text.size * scale,
            height: BUTTON_MEDIUM * scale,
            icon: if phone { ICON_COMPACT * scale } else { px(19.) },
            gap: if phone {
                SPACE_S1 * scale
            } else {
                SPACE_COMPACT
            },
            pad: SPACE_S2 * scale,
            icon_only: false,
            style: text,
        }
    }

    pub fn width(self, label: f32) -> f32 {
        label.ceil() + f32::from(self.icon + self.gap + self.pad * 2.)
    }

    pub fn button(
        self,
        id: &'static str,
        label: &'static str,
        icon: LinkIcon,
        colors: Palette,
    ) -> Button {
        let (name, leading) = match icon {
            LinkIcon::Leading(name) => (name, true),
            LinkIcon::Trailing(name) => (name, false),
        };
        Button::animated(id, label, LINK_MS, move |f| {
            let text = (!self.icon_only).then(|| {
                self.style
                    .label(div().min_w_0().truncate(), label)
                    .font_weight(FontWeight::MEDIUM)
            });
            let icon = div()
                .relative()
                .flex_none()
                .when(
                    matches!(name, IconName::ChevronRight | IconName::ArrowUpRight),
                    |el| el.left(px(2. * f.hover)),
                )
                .when(matches!(name, IconName::ArrowUpRight), |el| {
                    el.top(px(-2. * f.hover))
                })
                .child(glyph(name, self.icon.into(), 0., 1. - f.depth * 0.12));
            let face = row()
                .relative()
                .top(px(f.depth))
                .gap(self.gap)
                .h(self.height)
                .text_color(colors.text.blend(colors.accent_ink.opacity(f.tint)));
            let face = if leading {
                face.child(icon).children(text)
            } else {
                face.children(text).child(icon)
            };
            let face = face.child(
                div()
                    .absolute()
                    .left_0()
                    .bottom(SPACE_S2)
                    .h(STROKE_DIVIDER)
                    .w(gpui_kit::relative(f.hover))
                    .bg(colors.accent),
            );
            div().flex().px(self.pad).child(face)
        })
    }
}

/// The shared color is independent of the layout and keyboard targets.
fn primary_fill(f: ButtonMotion, ink: ActionInk) -> Hsla {
    ink.fill
        .blend(ink.hover.opacity(f.hover.clamp(0., 1.)))
        .blend(ink.pressed.opacity(f.depth.clamp(0., 1.)))
}

fn primary(f: ButtonMotion, ink: ActionInk) -> Div {
    let fill = primary_fill(f, ink);

    div().bg(fill).g2(Curve::Pill).rounded(RADIUS_CONTROL)
}

fn play(scale: f32, phone_scale: Option<f32>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (width, height) =
                phone_scale.map_or((16. * 20. / 22., 20. * 20. / 22.), |s| (12.5 * s, 13. * s));
            let at = |a: f32, b: f32| {
                bounds.center() + point(px(a * width * scale), px(b * height * scale))
            };
            let mut path = PathBuilder::fill();
            path.move_to(at(-0.5, -0.5));
            path.line_to(at(0.5, 0.));
            path.line_to(at(-0.5, 0.5));
            path.close();

            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .w(px(phone_scale.map_or(20., |s| 16. * s)))
    .h(px(phone_scale.map_or(22., |s| 16. * s)))
}

/// One pressing face for launch, create and save. Keep its outer hit box fixed.
pub fn button(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    compact: bool,
    enabled: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);
    let ink = ActionInk::new(c);

    Button::animated(id, title, 320, move |f| {
        let surface = if enabled {
            primary(f, ink).relative().top(px(f.depth))
        } else {
            div().bg(c.surface_disabled).g2(Curve::Pill)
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
            .px(ui_length(if compact { SPACE_COMPACT } else { SPACE_S4 }))
            .gap(ui_length(if compact { SPACE_TIGHT } else { SPACE_S2 }))
            .text_color(color)
            .child(div().absolute().inset_0().child(surface.size_full()))
            .child(
                row()
                    .relative()
                    .top(px(f.depth))
                    .gap(ui_length(if compact { SPACE_S1 } else { SPACE_S2 }))
                    .child(glyph(icon, 18., 0., 1. - 0.12 * f.depth))
                    .child(
                        TEXT_LABEL
                            .label(div(), title)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
    })
    .state(ButtonState::disabled_if(!enabled))
}

/// Sizes of the launch button, its menu arrow and the link beside them, in window pixels.
#[derive(Clone, Copy)]
pub struct LaunchSize {
    pub phone: bool,
    /// Use the smaller type and spacing.
    pub small: bool,
    /// Drop the text of the detail link.
    pub narrow: bool,
    pub gap: f32,
    pub detail_pad: f32,
    pub scale: f32,
    pub tall: f32,
    pub side: f32,
    pub main: f32,
}

#[derive(Clone, Copy)]
pub struct SplitButton {
    pub size: LaunchSize,
    pub colors: Palette,
    pub ink: ActionInk,
}

impl SplitButton {
    pub fn button(
        self,
        id: &'static str,
        label: &'static str,
        leading: Option<IconName>,
        open: bool,
    ) -> Button {
        let size = self.size;
        let menu_width = px(size.side);
        let anchor = menu::take_split_anchor(menu_width);
        Button::animated(id, label, 320, move |motion| {
            let face = motion.hero_face(size.scale);
            let fill = primary_fill(motion, self.ink);
            if let Some(paint) = &anchor {
                paint(fill, face);
            }
            let width = px(size.main + size.side);
            let height = px(size.tall);
            let divider = if size.phone {
                METRIC_SPLIT_DIVIDER_PHONE * size.scale
            } else {
                METRIC_SPLIT_DIVIDER
            } * face.scale;
            // Both regions follow the same transform. Only the static layout
            // boundary, never a moving glyph or spring, decides which action fires.
            let x = |offset: f32| {
                face.offset.x + face.outset.x * (2. * offset / (size.main + size.side) - 1.)
            };
            let title = row()
                .relative()
                .left(x(size.main * 0.5))
                .top(face.offset.y)
                .w(px(size.main))
                .h(height)
                .justify_center();
            let title = if let Some(icon) = leading {
                title
                    .gap(ui_length(SPACE_S2))
                    .child(glyph(
                        icon,
                        f32::from(ICON_SMALL) * size.scale,
                        0.,
                        face.scale,
                    ))
                    .child(
                        TEXT_ACTION
                            .label(div(), label)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
            } else {
                let text = if size.small { TEXT_ACTION } else { TEXT_H3 };
                title
                    .gap(if size.small { SPACE_S2 } else { SPACE_S3 })
                    .when(size.phone, |el| {
                        el.gap(SPACE_COMPACT * size.scale).pr(SPACE_S3 * size.scale)
                    })
                    .child(play(face.scale, size.phone.then_some(size.scale)))
                    .child(text.label(div(), label).font_weight(if size.phone {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::SEMIBOLD
                    }))
            };

            row()
                .relative()
                .gap_0()
                .w(width)
                .h(height)
                .text_color(self.colors.on_accent)
                .when(anchor.is_none(), |el| {
                    el.child(face.place(div().bg(fill).g2(Curve::Pill), Pixels::ZERO))
                })
                .child(title)
                .child(
                    div()
                        .absolute()
                        .left(px(size.main) + x(size.main))
                        .top(face.offset.y + (height - divider) * 0.5)
                        .w(STROKE_DIVIDER)
                        .h(divider)
                        .bg(self.colors.on_accent.opacity(0.34)),
                )
                .child(
                    row()
                        .relative()
                        .left(x(size.main + size.side * 0.5))
                        .top(face.offset.y)
                        .justify_center()
                        .w(px(size.side))
                        .child(menu::Arrow {
                            id,
                            open,
                            size: ICON_MEDIUM,
                            scale: face.scale,
                        }),
                )
        })
        .split_action(menu_width)
        .focus_curve(Curve::Pill)
    }
}

impl LaunchSize {
    /// Keep a standard-height toolbar action and its arrow in one moving face.
    pub fn toolbar(text: f32, scale: f32) -> Self {
        let content = SPACE_COMPACT * 2. + ICON_SMALL + SPACE_S2;
        let height = f32::from(BUTTON_MEDIUM) * scale;
        Self {
            main: (text + f32::from(content)) * scale + f32::from(STROKE_DIVIDER),
            side: height,
            tall: height,
            ..Self::standard(true, scale)
        }
    }

    /// The library and the home summary share both halves of the launch button.
    pub fn standard(phone: bool, scale: f32) -> Self {
        let (main, side, tall) = if phone {
            (138., 40., 48.)
        } else {
            (166., 48., 54.)
        };
        Self {
            phone,
            small: phone,
            narrow: false,
            scale,
            main: main * scale,
            side: side * scale,
            tall: tall * scale,
            gap: if phone {
                logical::SPACE_S3
            } else {
                logical::SPACE_S5
            },
            detail_pad: if phone {
                logical::SPACE_S2 * scale
            } else {
                11.
            },
        }
    }

    pub fn detail_size(self) -> Pixels {
        Link::standard(self.phone, self.scale).size
    }

    /// Give up the link's extra padding, then its text, before narrowing the launch face.
    pub fn fit(mut self, width: f32, label: f32) -> Self {
        let link = Link::standard(self.phone, self.scale);
        let spare = width - self.main - self.side - f32::from(link.icon);
        let available = spare - label.ceil() - f32::from(link.gap);
        let minimum = logical::SPACE_S2 * self.scale;
        self.narrow = available < minimum;
        let room = if self.narrow { spare } else { available };
        self.gap = self.gap.min(room.max(minimum));
        let pad = if self.narrow {
            logical::SPACE_S1
        } else {
            self.detail_pad
        };
        self.detail_pad = pad.min(((room - self.gap) * 0.5).max(0.));
        self.main += (spare - self.gap).min(0.);
        self
    }

    pub fn detail(self, id: &'static str, label: &'static str, colors: Palette) -> Button {
        let mut link = Link::standard(self.phone, self.scale);
        link.pad = px(self.detail_pad);
        link.icon_only = self.narrow;
        link.button(
            id,
            label,
            LinkIcon::Trailing(IconName::ArrowUpRight),
            colors,
        )
        .fixed_action()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_measures_both_targets_with_one_physical_divider() {
        let text = 62.;
        let width = text + f32::from(SPACE_COMPACT * 2. + ICON_SMALL + SPACE_S2 + BUTTON_MEDIUM);
        for scale in [0.88, 1., 1.25, 1.5, 2.] {
            let size = LaunchSize::toolbar(text, scale);
            assert_eq!(size.side, size.tall);
            assert!(
                (size.main + size.side - width * scale - f32::from(STROKE_DIVIDER)).abs() < 0.001
            );
        }
    }

    #[test]
    fn landscape_home_preserves_the_library_split_and_detail_label() {
        let s = 0.88;
        let library = LaunchSize::standard(true, s);
        let home = library.fit(267. * s, 56. * s);
        assert!(!home.narrow);
        assert_eq!((library.main + library.side).round(), 157.);
        assert_eq!(library.tall.round(), 42.);
        assert_eq!(library.main, home.main);
        assert_eq!(library.side, home.side);
        assert_eq!(library.tall, home.tall);
    }

    #[test]
    fn narrow_home_keeps_the_menu_and_detail_icon_in_the_column() {
        for s in [0.88, 1., 1.25] {
            let width = 188. * s;
            let size = LaunchSize::standard(true, s).fit(width, 114. * s);
            assert!(size.narrow);
            assert_eq!(size.side, 40. * s);
            let link = size.gap + size.detail_pad * 2. + 14. * s;
            assert!(size.main + size.side + link <= width + 0.01);
        }
    }
}
