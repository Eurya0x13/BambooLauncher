//! The popup owns scrolling and the moving selection. Each row owns a fixed hit target.
use super::*;
use crate::design_system::tokens::{METRIC_MENU_ITEM_HEIGHT, MOTION_SETTLE};
use crate::design_system::{ButtonMotion, ButtonState, ControlSize, content::text::InlineText};
use gpui_kit::{Bounds, Point};

/// Layout, highlight and drag hit testing must agree even if the input source changes.
pub(super) fn row_height(window: &Window) -> f32 {
    let height = ui_length(METRIC_MENU_ITEM_HEIGHT).to_pixels(window.rem_size());
    f32::from(window.pixel_snap(height))
}

// MenuList.kt keeps a row concentric with the enclosing panel. The caller
// includes any content zoom in scale, so these lengths are already in pixels.
fn row_radius(scale: f32) -> Pixels {
    (panel_radius(scale) - SPACE_S2 * scale).max(SPACE_S1 * scale)
}

pub(super) fn row_curve(scale: f32) -> Curve {
    Curve::Uniform(row_radius(scale))
}

fn band_inset(height: Pixels, row: f32, scale: f32) -> Pixels {
    let stretch = ((f32::from(height) - row) / row).clamp(0., 1.);
    SPACE_TIGHT * scale * stretch
}

fn fill_band(body: Div, fill: Hsla, radius: Pixels, clip: Option<&picker::Clip>) -> Div {
    match clip {
        Some(clip) => clip.highlight(body, fill, radius),
        None => body.bg(fill).g2(Curve::Uniform(radius)),
    }
}

pub(super) fn selection_band(
    top: Pixels,
    row: f32,
    scale: f32,
    clip: Option<&picker::Clip>,
    cx: &App,
) -> Div {
    let band = div().absolute().w_full().top(top).h(px(row));
    fill_band(band, palette(cx).surface_selected, row_radius(scale), clip)
}

fn pressed_band(press: f32, fill: Hsla, radius: Pixels, clip: Option<&picker::Clip>) -> Div {
    let factor = 1. - 0.04 * press;
    let inset = gpui_kit::relative((1. - factor) * 0.5);
    let body = div()
        .absolute()
        .top(inset)
        .bottom(inset)
        .left(inset)
        .right(inset);
    fill_band(body, fill, radius * factor, clip)
}

fn follow(distance: f32, half: f32, amount: f32) -> Pixels {
    px((distance / half.max(1.)).tanh() * amount)
}

fn highlight_fill(cx: &App) -> Hsla {
    let c = palette(cx);
    let alpha = if c.canvas.l < 0.5 { 0.12 } else { 0.08 };
    c.text.opacity(alpha)
}

/// Edges use the list's local coordinates, including scroll and any dividers.
pub(super) fn drag_band(
    edges: (Pixels, Pixels),
    pointer: Option<(Point<Pixels>, Bounds<Pixels>)>,
    (opacity, press): (f32, f32),
    scale: f32,
    row: f32,
    clip: Option<&picker::Clip>,
    cx: &App,
) -> Div {
    let (top, bottom) = edges;
    let height = (bottom - top).abs();
    let inset = band_inset(height, row, scale);
    let radius = row_radius(scale) + inset;
    let fill = highlight_fill(cx).opacity(opacity);
    let (dx, dy) = pointer.map_or((px(0.), px(0.)), |(position, bounds)| {
        let at = position - bounds.origin;
        let width = bounds.size.width;
        let amount = logical::METRIC_MENU_ITEM_FOLLOW * scale * press.clamp(0., 1.);
        let mid = width * 0.5;
        let x = follow((at.x - mid).into(), (mid - inset).into(), amount);
        let y = follow(
            (at.y - (top + bottom) * 0.5).into(),
            (height * 0.5).into(),
            amount,
        );
        (x, y)
    });
    div()
        .absolute()
        .left(inset + dx)
        .right(inset - dx)
        .top(top.min(bottom) + dy)
        .h(height)
        .child(pressed_band(press, fill, radius, clip))
}

/// The picker can animate a selection and a drag highlight independently between rows.
#[derive(Clone, Default)]
pub(super) struct Highlight {
    pub(super) tracking: bool,
    pub(super) icons: bool,
    pub(super) sliding: bool,
    pub(super) clip: Option<picker::Clip>,
}

pub(super) type Command = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct MenuItem {
    id: ElementId,
    pub(super) label: SharedString,
    kind: Kind,
    disabled: bool,
    pub(super) run: Command,
}

impl MenuItem {
    pub(super) fn new(
        id: impl Into<ElementId>,
        label: SharedString,
        kind: Kind,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label,
            kind,
            disabled: false,
            run: Rc::new(run),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(super) fn enabled(&self) -> bool {
        !self.disabled
    }

    pub(super) fn has_icon(&self) -> bool {
        !matches!(self.kind, Kind::Value { mark: None, .. })
    }

    pub(super) fn is_value(&self) -> bool {
        matches!(self.kind, Kind::Value { .. })
    }

    pub(super) fn selected(&self) -> bool {
        matches!(self.kind, Kind::Value { selected: true, .. })
    }

    pub(super) fn divider(&self) -> bool {
        matches!(self.kind, Kind::Action { divider: true, .. })
    }

    pub(super) fn button(
        self,
        height: Pixels,
        focused: bool,
        highlight: Highlight,
        window: &Window,
        cx: &App,
    ) -> Button {
        let value = self.is_value();
        let selected = self.selected();
        let disabled = self.disabled;
        let scale = f32::from(window.rem_size()) / 16.;
        let (id, spoken, run, paint) = self.face(height, focused, highlight, window, cx);
        let button = Button::animated(id, spoken, MOTION_SETTLE.as_millis() as u64, paint)
            .size(ControlSize::Small)
            .full_width()
            .focus_inside(row_curve(scale))
            .state(ButtonState::disabled_if(disabled));

        let button = if value {
            button.selected_in_content(selected)
        } else {
            button
        };
        if disabled {
            button
        } else {
            button.on_click(move |_, window, cx| run(window, cx))
        }
    }

    // Retiring pickers draw the same rows without creating buttons or focus nodes.
    pub(super) fn passive(
        self,
        height: Pixels,
        highlight: Highlight,
        window: &Window,
        cx: &App,
    ) -> Div {
        let (_, _, _, paint) = self.face(height, false, highlight, window, cx);
        paint(ButtonMotion::default())
    }

    fn face(
        self,
        height: Pixels,
        focused: bool,
        highlight: Highlight,
        window: &Window,
        cx: &App,
    ) -> (
        ElementId,
        SharedString,
        Command,
        impl FnOnce(ButtonMotion) -> Div + 'static + use<>,
    ) {
        let selected = self.selected();
        let (mark, detail, danger) = match self.kind {
            Kind::Action {
                glyph,
                detail,
                danger,
                ..
            } => (Some(Mark::Glyph(glyph)), detail, danger),
            Kind::Value { mark, count, .. } => (mark, count.map(|n| n.to_string()), false),
        };
        let label = self.label;
        let spoken = detail.as_ref().map_or_else(
            || label.clone(),
            |state| format!("{label} - {state}").into(),
        );
        let disabled = self.disabled;
        let Highlight {
            tracking,
            icons,
            sliding,
            clip,
        } = highlight;
        let side = ui_length(ICON_MENU_LEADING).to_pixels(window.rem_size());
        let check = ui_length(ICON_INLINE).to_pixels(window.rem_size());
        let scale = f32::from(window.rem_size()) / 16.;
        let c = palette(cx);
        let reduce = cx.reduce_motion();
        let highlight_color = highlight_fill(cx);
        let paint = move |f: ButtonMotion| {
            let active = !disabled && !tracking;
            let hover = if active {
                f.tint.max(f32::from(focused)).clamp(0., 1.)
            } else {
                0.
            };
            let press = if active { f.depth.clamp(0., 1.) } else { 0. };
            let tint = hover.max(press);
            let fill = highlight_color.opacity(tint);
            let fg = if disabled {
                c.text_disabled
            } else if danger {
                c.danger
            } else if selected {
                c.on_selected
            } else {
                c.text
            };
            let motion = if reduce || !active {
                Default::default()
            } else {
                f
            };
            let label = TEXT_MENU_ITEM.label(div().flex_1().min_w_0().truncate(), label);
            let content = row()
                .w_full()
                .h(height)
                .px(ui_length(SPACE_S3))
                .gap_0()
                .text_color(fg);
            // Mochi MenuList compresses only the pressed highlight to 96%. The label,
            // focus ring and hit target keep their original bounds.
            let depth = if reduce { 0. } else { press };
            let radius = row_radius(scale);
            let content = content
                .when(icons, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .size(side)
                            .mr(ui_length(SPACE_S3))
                            .children(mark.map(|mark| {
                                let ink = if !disabled
                                    && matches!(mark, Mark::Glyph(IconName::StarFill))
                                {
                                    c.accent_ink
                                } else {
                                    fg
                                };
                                mark.paint(side, motion).text_color(ink)
                            })),
                    )
                })
                .child(label)
                .children(detail.map(|detail| {
                    let slot = div().flex_none().ml(ui_length(SPACE_S3));
                    TEXT_LABEL
                        .apply(TEXT_LABEL.label_group(slot, &detail))
                        .text_color(if disabled { fg } else { c.text_muted })
                        .child(InlineText::new("menu-counter").counter_label(detail))
                }))
                .children(selected.then(|| {
                    div().flex_none().text_color(fg).child(draw_glyph(
                        IconName::Check,
                        check.into(),
                        0.,
                        1.,
                    ))
                }));
            // Only the contact layer shrinks. The Material selection stays full size.
            let body = div()
                .relative()
                .w_full()
                .h(height)
                .when(tint > 0., |body| {
                    body.child(pressed_band(depth, fill, radius, clip.as_ref()))
                })
                .when(selected && !sliding, |body| {
                    let band = div().absolute().inset_0();
                    body.child(fill_band(band, c.surface_selected, radius, clip.as_ref()))
                });
            match clip {
                Some(clip) => body.child(clip.ink(content)),
                None => body.child(content),
            }
        };
        (self.id, spoken, self.run, paint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_tracks_the_pointer_without_crossing_the_follow_limit() {
        assert_eq!(follow(0., 0., 3.), px(0.));
        assert_eq!(follow(10., 4., 0.), px(0.));
        assert_eq!(follow(-100., 2., 3.), px(-3.));
        assert!(follow(5., 20., 3.) < follow(5., 10., 3.));
    }

    #[test]
    fn shared_menu_metrics_fit_the_label_and_both_marks() {
        let height = METRIC_MENU_ITEM_HEIGHT;
        assert_eq!(height, px(34.));
        assert_eq!(TEXT_MENU_ITEM.size, px(14.));
        assert_eq!(ICON_MENU_LEADING, px(18.));
        assert!(height >= TEXT_MENU_ITEM.line_height + SPACE_S1 * 2.);
        assert!(height > ICON_MENU_LEADING.max(ICON_INLINE));
        assert_eq!(choice_padding(), px(60.));
    }

    #[test]
    fn rows_and_moving_bands_follow_the_scaled_panel_corner() {
        for scale in [0.88, 1., 1.1, 1.5, 2.] {
            let row = logical::METRIC_MENU_ITEM_HEIGHT * scale;
            let radius = row_radius(scale);
            let panel = logical::RADIUS_PICKER_MENU;
            let inner = panel - logical::SPACE_S2;
            assert_eq!(panel_radius(scale), px(panel * scale));
            assert!((radius - px(inner * scale)).abs() < px(0.001));
            assert!(radius <= px(row * 0.5));
            for (height, extra) in [(1., 0.), (1.5, 3.), (2., 6.), (4., 6.)] {
                let inset = band_inset(px(height * row), row, scale);
                assert!((inset - px(extra * scale)).abs() < px(0.001));
                assert!((radius + inset - px((inner + extra) * scale)).abs() < px(0.001));
            }
        }
    }
}
