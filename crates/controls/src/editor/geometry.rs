//! ControlProfile.computeRect/updateFromRect in safe-area-local coordinates.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

impl Canvas {
    pub fn new(width: f32, height: f32, scale: f32) -> Self {
        let valid = |n: f32| if n.is_finite() && n > 0. { n } else { 1. };
        Self {
            width: valid(width),
            height: valid(height),
            scale: valid(scale),
        }
    }

    pub fn grid_step(self) -> f32 {
        24. * self.scale
    }

    pub fn place(self, widget: &TouchWidget) -> Rect {
        use WidgetAnchor::*;
        let width = self.width.min(widget.width * self.scale);
        let height = self.height.min(widget.height * self.scale);
        let dx = widget.x * self.scale;
        let dy = widget.y * self.scale;
        let x = match widget.anchor {
            TopRight | CenterRight | BottomRight => self.width - width - dx,
            TopCenter | Center | BottomCenter => (self.width - width) * 0.5 + dx,
            _ => dx,
        };
        let y = match widget.anchor {
            BottomLeft | BottomCenter | BottomRight => self.height - height - dy,
            CenterLeft | Center | CenterRight => (self.height - height) * 0.5 + dy,
            _ => dy,
        };
        Rect {
            x,
            y,
            width,
            height,
        }
        .clipped(self)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    fn clipped(mut self, canvas: Canvas) -> Self {
        self.x = self.x.clamp(0., (canvas.width - self.width).max(0.));
        self.y = self.y.clamp(0., (canvas.height - self.height).max(0.));
        self
    }

    fn corner(self, x: f32, y: f32, scale: f32) -> Option<(bool, bool)> {
        let radius = (12. * scale).min(self.width.min(self.height) * 0.28);
        for left in [true, false] {
            for top in [true, false] {
                let dx = x - if left { self.x } else { self.x + self.width };
                let dy = y - if top { self.y } else { self.y + self.height };
                if dx.hypot(dy) <= radius {
                    return Some((left, top));
                }
            }
        }
        None
    }

    fn apply(self, w: &mut TouchWidget, canvas: Canvas, resize: bool) {
        use WidgetAnchor::*;
        let (cx, cy) = self.center();
        let right = cx >= canvas.width * 0.5;
        let bottom = cy >= canvas.height * 0.5;
        w.anchor = match (right, bottom) {
            (true, true) => BottomRight,
            (true, false) => TopRight,
            (false, true) => BottomLeft,
            (false, false) => TopLeft,
        };
        let x = if right {
            canvas.width - self.x - self.width
        } else {
            self.x
        };
        let y = if bottom {
            canvas.height - self.y - self.height
        } else {
            self.y
        };
        w.x = x.max(0.) / canvas.scale;
        w.y = y.max(0.) / canvas.scale;
        if resize {
            w.width = self.width / canvas.scale;
            w.height = self.height / canvas.scale;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    canvas: Canvas,
    start: (f32, f32),
    original: Rect,
    rect: Rect,
    corner: Option<(bool, bool)>,
    moved: bool,
    guides: (Option<f32>, Option<f32>),
}

impl Drag {
    fn resize(self, widget: &TouchWidget, dx: f32, dy: f32, left: bool, top: bool) -> Rect {
        let (min, max) = if widget.kind == WidgetKind::Joystick {
            (84., 220.)
        } else {
            (32., 160.)
        };
        let min = min * self.canvas.scale;
        let max = max * self.canvas.scale;
        let r = self.original;
        let x = if left { r.x + r.width } else { r.x };
        let y = if top { r.y + r.height } else { r.y };
        let max_w = max.min(if left { x } else { self.canvas.width - x });
        let max_h = max.min(if top { y } else { self.canvas.height - y });
        let w = r.width + if left { -dx } else { dx };
        let h = r.height + if top { -dy } else { dy };
        let (width, height) = if widget.shape == WidgetShape::Circle {
            let side = ((w + h) * 0.5).max(min).min(max_w).min(max_h);
            (side, side)
        } else {
            (w.max(min).min(max_w), h.max(min).min(max_h))
        };
        Rect {
            x: if left { x - width } else { x },
            y: if top { y - height } else { y },
            width,
            height,
        }
    }
}

struct Alignment {
    origin: f32,
    size: f32,
    extent: f32,
    threshold: f32,
    guide: Option<f32>,
    offset: f32,
}

impl Alignment {
    fn new(origin: f32, size: f32, extent: f32, threshold: f32) -> Self {
        let mut axis = Self {
            origin,
            size,
            extent,
            threshold,
            guide: None,
            offset: 0.,
        };
        axis.consider(extent * 0.5, origin + size * 0.5);
        axis
    }

    fn consider(&mut self, line: f32, edge: f32) {
        let offset = line - edge;
        if offset.abs() <= self.threshold
            && self.origin + offset >= 0.
            && self.origin + offset + self.size <= self.extent
            && (self.guide.is_none() || offset.abs() < self.offset.abs())
        {
            self.guide = Some(line);
            self.offset = offset;
        }
    }

    fn align(&mut self, start: f32, size: f32) {
        for line in [start, start + size * 0.5, start + size] {
            for fraction in [0., 0.5, 1.] {
                self.consider(line, self.origin + self.size * fraction);
            }
        }
    }
}

impl Editor {
    pub fn bounds(&self, target: Target, canvas: Canvas) -> Option<Rect> {
        if self.selected() == Some(target)
            && let Some(drag) = self.drag.filter(|d| d.canvas == canvas)
        {
            return Some(drag.rect);
        }
        Some(canvas.place(self.control(target)?.as_ref()))
    }

    pub fn hit(&self, x: f32, y: f32, canvas: Canvas) -> Option<Target> {
        self.nearest(x, y, canvas, false)
    }

    pub(super) fn nearest(&self, x: f32, y: f32, canvas: Canvas, swipe: bool) -> Option<Target> {
        if !(0. ..=canvas.width).contains(&x) || !(0. ..=canvas.height).contains(&y) {
            return None;
        }
        let mut best = None;
        let mut best_distance = f32::INFINITY;
        let mut direct = false;
        for target in self.visible().into_iter().rev() {
            let w = self.control(target)?;
            if swipe && !preview::swipable(&w) {
                continue;
            }
            let r = canvas.place(&w);
            let (cx, cy) = r.center();
            let distance = (x - cx).hypot(y - cy);
            let round = w.kind == WidgetKind::Joystick || w.shape == WidgetShape::Circle;
            let outside = if self.testing && round {
                distance - r.width.min(r.height) * 0.5
            } else {
                ((x - cx).abs() - r.width * 0.5).max((y - cy).abs() - r.height * 0.5)
            };
            let pad = if self.testing { w.hitbox_pad } else { 8. };
            if outside > pad * canvas.scale {
                continue;
            }
            let inside = self.testing && outside <= 0.;
            if inside && !matches!(target, Target::Widget(_)) {
                return Some(target);
            }
            if (inside && !direct) || (inside == direct && distance < best_distance) {
                best = Some(target);
                best_distance = distance;
                direct = inside;
            }
        }
        best
    }

    pub fn nudge(&mut self, dx: f32, dy: f32, canvas: Canvas) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        self.edit(|w| {
            let original = canvas.place(w);
            let mut r = original;
            r.x += dx * canvas.scale;
            r.y += dy * canvas.scale;
            r = r.clipped(canvas);
            if r != original {
                r.apply(w, canvas, false);
            }
        })
    }

    pub fn resize(&mut self, width: f32, height: f32, canvas: Canvas) -> bool {
        if !width.is_finite() || !height.is_finite() || self.selected() == Some(Target::Settings) {
            return false;
        }
        let input = self.selected() == Some(Target::Input);
        self.edit(|w| {
            let original = canvas.place(w);
            let (cx, cy) = original.center();
            w.width = if input { width.min(80.) } else { width };
            w.height = if input || w.shape == WidgetShape::Circle {
                w.width
            } else {
                height
            };
            w.clamp();
            let mut r = canvas.place(w);
            if r.width == original.width && r.height == original.height {
                return;
            }
            r.x = cx - r.width * 0.5;
            r.y = cy - r.height * 0.5;
            r.clipped(canvas).apply(w, canvas, false);
        })
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some_and(|d| d.moved)
    }

    pub fn guides(&self) -> (Option<f32>, Option<f32>) {
        self.drag.map_or((None, None), |d| d.guides)
    }

    pub fn begin_drag(&mut self, x: f32, y: f32, canvas: Canvas) -> bool {
        if self.testing || !x.is_finite() || !y.is_finite() {
            return false;
        }
        self.prepare();
        let corner = self.selected().and_then(|target| {
            if !matches!(target, Target::Widget(_)) {
                return None;
            }
            self.bounds(target, canvas)?.corner(x, y, canvas.scale)
        });
        if corner.is_none() {
            self.draft.selected = self.hit(x, y, canvas);
        }
        let Some(w) = self.selected_widget() else {
            return false;
        };
        let original = canvas.place(&w);
        self.drag = Some(Drag {
            canvas,
            start: (x, y),
            original,
            rect: original,
            corner,
            moved: false,
            guides: (None, None),
        });
        true
    }

    pub fn drag_to(&mut self, x: f32, y: f32, canvas: Canvas) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        if drag.canvas != canvas || !x.is_finite() || !y.is_finite() {
            self.end_drag(true);
            return false;
        }
        let dx = x - drag.start.0;
        let dy = y - drag.start.1;
        if !drag.moved && dx.hypot(dy) < 3. * canvas.scale {
            return false;
        }
        drag.moved = true;
        drag.guides = (None, None);
        if let Some((left, top)) = drag.corner {
            let Some(widget) = self.selected_widget() else {
                return false;
            };
            drag.rect = drag.resize(&widget, dx, dy, left, top);
        } else {
            let mut r = drag.original;
            r.x += dx;
            r.y += dy;
            r = r.clipped(canvas);
            if self.snap {
                let threshold = 4. * canvas.scale;
                let mut x = Alignment::new(r.x, r.width, canvas.width, threshold);
                let mut y = Alignment::new(r.y, r.height, canvas.height, threshold);
                for target in self.visible() {
                    if self.selected() == Some(target) {
                        continue;
                    }
                    if let Some(other) = self.bounds(target, canvas) {
                        x.align(other.x, other.width);
                        y.align(other.y, other.height);
                    }
                }
                r.x += x.offset;
                r.y += y.offset;
                drag.guides = (x.guide, y.guide);
            }
            drag.rect = r;
        }
        self.drag = Some(drag);
        true
    }

    pub fn end_drag(&mut self, cancelled: bool) {
        let Some(drag) = self.drag.take() else { return };
        if !cancelled && drag.moved && drag.rect != drag.original {
            self.edit(|w| drag.rect.apply(w, drag.canvas, drag.corner.is_some()));
        }
    }
}
