use super::{
    Card,
    artwork::{Accent, Key, ROWS, Surface},
    caption::Caption,
    landscape::Scene,
    selection::edge,
};
use gpui_kit::{
    App, Bounds, ContentMask, ElementId, IntoElement, Pixels, RenderOnce, SharedString, Styled,
    TextStyle, Window, canvas, point, px, size,
};
use std::{cell::RefCell, rc::Rc};

#[derive(IntoElement)]
pub struct Face {
    pub id: ElementId,
    pub card: Card,
    pub scene: Scene,
    pub night: bool,
    pub accent: Accent,
    pub title: SharedString,
    pub detail: SharedString,
    pub ink: f32,
}

struct Captions {
    card: Card,
    title: SharedString,
    detail: SharedString,
    style: TextStyle,
    lines: [Caption; 2],
}

struct Cached {
    key: Key,
    surfaces: [Surface; 2],
    captions: Option<Captions>,
}

type Cache = Rc<RefCell<Option<Cached>>>;

impl Cached {
    fn captions(&mut self, face: &Face, style: TextStyle, window: &Window) -> &[Caption; 2] {
        if self.captions.as_ref().is_none_or(|old| {
            old.title != face.title
                || old.detail != face.detail
                || old.card != face.card
                || old.style != style
        }) {
            let lines = self.surfaces.each_ref().map(|surface| {
                Caption::new(
                    face.card,
                    &face.title,
                    &face.detail,
                    surface,
                    &style,
                    window,
                )
            });
            self.captions = Some(Captions {
                card: face.card,
                title: face.title.clone(),
                detail: face.detail.clone(),
                style,
                lines,
            });
        }
        &self.captions.as_ref().unwrap().lines
    }
}

/// Merge consecutive scanlines with the same frontier. The phone mask is the
/// exact 180° rotation of the desktop one, starting at its bottom right badge.
fn spans(ink: f32, cols: u32, mut visit: impl FnMut(u32, u32, u32)) {
    let mut first = 0;
    let mut last = edge(ink, 0, cols);
    for row in 1..ROWS {
        let x = edge(ink, row, cols);
        if last != x {
            visit(first, row, last);
            first = row;
            last = x;
        }
    }
    visit(first, ROWS, last);
}

impl Face {
    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        cache: &Cache,
        style: TextStyle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let density = window.scale_factor();
        let key = Key::new(self.card, self.scene, self.night, self.accent, density);
        let mut cache = cache.borrow_mut();
        if cache.as_ref().is_none_or(|cached| cached.key != key) {
            if let Some(old) = cache.take() {
                for surface in old.surfaces {
                    let _ = window.drop_image(surface.image);
                }
            }
            *cache = Some(Cached {
                key,
                surfaces: key.render(),
                captions: None,
            });
        }

        let cached = cache.as_mut().unwrap();
        let images = cached
            .surfaces
            .each_ref()
            .map(|surface| surface.image.clone());
        let captions = cached.captions(self, style, window);
        let top = px(self.card.reveal);
        let land = Bounds::new(
            bounds.origin + point(px(0.), top),
            size(bounds.size.width, bounds.size.height - top),
        );
        let radius = Default::default();
        let mut layer = |i: usize, clip: Bounds<Pixels>, window: &mut Window| {
            let _ = window.paint_image(land, land, radius, images[i].clone(), 0, false);
            captions[i].paint(bounds.origin, clip, window, cx);
        };
        if self.ink <= 0. || self.ink >= 1. {
            layer(usize::from(self.ink >= 1.), bounds, window);
            return;
        }

        // Align shared mask edges in device pixels to avoid gaps at fractional scales.
        let snap = |p: Pixels| (p * density).round() / density;
        let y = |row| snap(land.top() + land.size.height * (row as f32 / ROWS as f32));
        spans(self.ink, key.cols, |start, end, x| {
            let width = land.size.width * (x as f32 / key.cols as f32);
            let (front, y0, y1) = if self.card.pocket {
                (land.right() - width, ROWS - end, ROWS - start)
            } else {
                (land.left() + width, start, end)
            };
            // Never stack two antialiased corner pixels. Each side of the
            // frontier owns its background and its caption exactly once.
            let left = usize::from(!self.card.pocket);
            let spans = [(left, land.left(), front), (1 - left, front, land.right())];
            for (index, x0, x1) in spans {
                if snap(x1) <= snap(x0) {
                    continue;
                }
                let clip = Bounds::from_corners(point(snap(x0), y(y0)), point(snap(x1), y(y1)));
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    layer(index, clip, window);
                });
            }
        });
    }
}

impl RenderOnce for Face {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            cx.on_release_in(window, |cache: &mut Cache, window, cx| {
                if let Some(old) = cache.take() {
                    for surface in old.surfaces {
                        cx.drop_image(surface.image, Some(window));
                    }
                }
            })
            .detach();
            Cache::default()
        });
        let cache = state.read(cx).clone();
        let style = window.text_style();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| self.paint(bounds, &cache, style, window, cx),
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesced_clips_preserve_each_scanline() {
        for cols in [72, 140, 371] {
            for step in 0..=360 {
                let ink = step as f32 / 360.;
                let mut widths = [0; ROWS as usize];
                spans(ink, cols, |start, end, width| {
                    for x in &mut widths[start as usize..end as usize] {
                        assert_eq!(*x, 0);
                        *x = width;
                    }
                });

                for (y, &width) in widths.iter().enumerate() {
                    assert_eq!(width, edge(ink, y as u32, cols));
                }
            }
        }
    }
}
