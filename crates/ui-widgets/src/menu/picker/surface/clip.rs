//! The tray clips the list independently of its fused outer surface.

use super::{Blob, Frame, Shared};
use crate::design_system::Curve;
use crate::design_system::tokens::{ICON_MENU_LEADING, TEXT_MENU_ITEM, ui_length};
use crate::menu::panel_radius;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, ParentElement as _, Path, PathBuilder, Pixels,
    Styled as _, Window, canvas, point, px, size,
};

impl Blob {
    /// Horizontal slice through the same superellipse used to trace the outer edge.
    fn span(self, y: f32) -> [f32; 2] {
        let half = self.rect.size.height * 0.5;
        let dy = (y - self.rect.center().y).abs() - half;
        let r = self.radius;
        let inset = if dy <= -r {
            0.
        } else if dy > 0. {
            return [self.rect.center().x; 2];
        } else {
            let t = (1. + dy / r).clamp(0., 1.);
            r * (1. - (1. - t.powf(Self::N)).powf(1. / Self::N))
        };
        [self.rect.left() + inset, self.rect.right() - inset]
    }

    fn intersect_band(self, band: Blob) -> Option<Path> {
        let overlap = self.rect.intersect(&band.rect);
        if overlap.is_empty() {
            return None;
        }
        let n = overlap.size.height.ceil() as usize;
        let mut path = PathBuilder::fill();
        let mut right = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let y = overlap.top() + overlap.size.height * (i as f32 / n as f32);
            let [l, r] = self.span(y);
            let [a, b] = band.span(y);
            let (l, r) = (l.max(a), r.min(b));
            if l >= r {
                continue;
            }
            let p = point(px(l), px(y));
            if right.is_empty() {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
            right.push(point(px(r), px(y)));
        }
        if right.len() < 2 {
            return None;
        }
        for p in right.into_iter().rev() {
            path.line_to(p);
        }
        path.close();
        path.build().ok()
    }
}

#[derive(Clone)]
pub(in crate::menu) struct Clip {
    tray: Blob,
    state: Shared,
}

impl Clip {
    pub(in crate::menu::picker) fn new(frame: &Frame, scale: f32, state: &Shared) -> Option<Self> {
        // Settled corners already fit around the padded rows.
        if frame.content <= 0.001
            || (frame.content_scale == 1. && px(frame.radius) <= panel_radius(scale))
        {
            return None;
        }
        Some(Self {
            tray: Blob::new(
                Bounds::new(point(frame.x, frame.y), size(frame.width, frame.height)),
                frame.radius,
            ),
            state: state.clone(),
        })
    }

    fn placed(&self) -> Blob {
        let origin = self.state.borrow().target.unwrap_or_default();
        Blob {
            rect: self.tray.rect + origin.map(f32::from),
            ..self.tray
        }
    }

    pub(in crate::menu) fn highlight(&self, body: Div, color: Hsla, radius: Pixels) -> Div {
        if color.a <= 0. {
            return body;
        }
        let clip = self.clone();
        body.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let tray = clip.placed();
                    let rect = bounds.map(f32::from);
                    if rect.top() >= tray.rect.top() + tray.radius
                        && rect.bottom() <= tray.rect.bottom() - tray.radius
                    {
                        Curve::Uniform(radius).paint(bounds, color, window);
                        return;
                    }
                    let row = Blob::new(rect, f32::from(radius));
                    if let Some(path) = tray.intersect_band(row) {
                        window.paint_path(path, color);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    pub(in crate::menu) fn ink(self, body: impl IntoElement) -> impl Element {
        Ink {
            clip: self,
            body: body.into_any_element(),
        }
    }
}

// GPUI has rectangular content masks. Use the narrowest span of the visible
// glyphs on each line, keeping layout, hit targets and scroll stride unchanged.
struct Ink {
    clip: Clip,
    body: AnyElement,
}

impl Element for Ink {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.body.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.body.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let tray = self.clip.placed();
        let line = ui_length(TEXT_MENU_ITEM.line_height.max(ICON_MENU_LEADING))
            .to_pixels(window.rem_size());
        let y = f32::from(bounds.center().y);
        let extent = f32::from(line.min(bounds.size.height)) * 0.5;
        let y = if y < tray.rect.center().y {
            y - extent
        } else {
            y + extent
        };
        let [left, right] = tray.span(y);
        let mask = ContentMask {
            bounds: Bounds::new(
                point(px(left), bounds.top()),
                size(px(right - left), bounds.size.height),
            ),
        };
        window.with_content_mask(Some(mask), |window| self.body.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_and_glyph_limits_follow_the_actual_tray_corners() {
        for radius in [20., 52.] {
            let rect = Bounds::new(point(12., 30.), size(185., 104.));
            let tray = Blob::new(rect, radius);
            for y in 30..=134 {
                for x in tray.span(y as f32) {
                    assert!(tray.distance(point(x, y as f32)).abs() < 0.001);
                }
            }
            let band = |top| Blob::new(Bounds::new(point(18., top), size(173., 24.)), 12.);
            assert!(tray.intersect_band(band(124.)).is_some());
            assert!(tray.intersect_band(band(135.)).is_none());
            assert_eq!(tray.span(135.), [rect.center().x; 2]);
        }
    }
}
