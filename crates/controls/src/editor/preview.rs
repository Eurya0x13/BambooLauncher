//! Local trial touches. No key or host command is dispatched from the editor.
use super::*;
use std::collections::{HashMap, HashSet};

pub(super) fn swipable(w: &TouchWidget) -> bool {
    w.kind != WidgetKind::Joystick && w.swipe_through && w.trigger == TriggerMode::Hold
}

#[derive(Default)]
pub(super) struct Preview {
    fingers: HashMap<u64, Finger>,
    toggled: HashSet<Target>,
}

struct Finger {
    target: Option<Target>,
    swipe: bool,
    stick: Option<Stick>,
}

struct Stick {
    center: (f32, f32),
    radius: f32,
    offset: (f32, f32),
}

impl Stick {
    fn update(&mut self, x: f32, y: f32) {
        let dx = x - self.center.0;
        let dy = y - self.center.1;
        // The board already applies the native 85% thumb travel when drawing.
        let length = dx.hypot(dy).max(self.radius);
        self.offset = (dx / length, dy / length);
    }
}

impl Editor {
    /// Independent preview for slider interactions, without copying undo history.
    pub fn preview(&self) -> Self {
        let store = TouchControlsStore {
            version: self.store().version,
            active_profile_id: self.profile().id.clone(),
            profiles: vec![self.profile().clone()],
        };
        let mut preview = Self::new(store, &self.language);
        preview.draft.selected = self.selected();
        preview.draft.layer = self.layer();
        preview.grid = self.grid;
        preview.snap = self.snap;
        preview
    }

    pub fn set_testing(&mut self, testing: bool) {
        self.prepare();
        self.testing = testing;
    }

    pub fn test_cancel(&mut self) {
        self.preview.fingers.clear();
        self.preview.toggled.clear();
    }

    /// Like the in-game overlay, a rejected finger releases only its own hold.
    /// Toggles latch on DOWN and reset only when the entire stream is cancelled.
    pub fn test_cancel_contact(&mut self, id: u64, active_touches: usize) {
        if active_touches == 1 {
            self.test_cancel();
        } else {
            self.test_up(id);
        }
    }

    pub fn test_up(&mut self, id: u64) {
        self.preview.fingers.remove(&id);
    }

    pub fn pressed(&self, target: Target) -> bool {
        self.testing
            && (self.preview.toggled.contains(&target)
                || self
                    .preview
                    .fingers
                    .values()
                    .any(|f| f.target == Some(target)))
    }

    fn stick(&self, target: Target) -> Option<&Stick> {
        self.preview
            .fingers
            .values()
            .find(|f| f.target == Some(target))?
            .stick
            .as_ref()
    }

    pub fn joystick(&self, target: Target) -> Option<(f32, f32)> {
        Some(self.stick(target)?.offset)
    }

    pub fn joystick_center(&self, target: Target) -> Option<(f32, f32)> {
        Some(self.stick(target)?.center)
    }

    pub fn test_down(&mut self, id: u64, x: f32, y: f32, canvas: Canvas) {
        if !self.testing
            || self.preview.fingers.contains_key(&id)
            || !(0. ..=canvas.width).contains(&x)
            || !(0. ..=canvas.height).contains(&y)
        {
            return;
        }
        let target = self.hit(x, y, canvas).or_else(|| {
            let guard = self.profile().look.edge_guard_dp * canvas.scale;
            if self.layer() != Layer::Game || x < guard || x >= canvas.width * 0.48 {
                return None;
            }
            self.visible().into_iter().find(|&t| {
                self.widget(t)
                    .is_some_and(|w| w.kind == WidgetKind::Joystick && w.floating)
            })
        });
        let Some(target) = target else { return };
        let Some(w) = self.widget(target) else { return };
        let mut finger = Finger {
            target: Some(target),
            swipe: swipable(&w) && !(self.layer() == Layer::Game && w.drag_look),
            stick: None,
        };
        if w.kind == WidgetKind::Joystick {
            if self.preview.fingers.values().any(|f| f.stick.is_some()) {
                return;
            }
            let r = canvas.place(&w);
            let radius = r.width.min(r.height) * 0.5;
            let center = if w.floating {
                (
                    x.clamp(radius, canvas.width - radius),
                    y.clamp(radius, canvas.height - radius),
                )
            } else {
                r.center()
            };
            let mut stick = Stick {
                center,
                radius,
                offset: (0., 0.),
            };
            stick.update(x, y);
            finger.stick = Some(stick);
        } else if w.trigger == TriggerMode::Toggle
            && !self
                .preview
                .fingers
                .values()
                .any(|f| f.target == Some(target))
            && !self.preview.toggled.remove(&target)
        {
            self.preview.toggled.insert(target);
        }
        self.preview.fingers.insert(id, finger);
    }

    pub fn test_move(&mut self, id: u64, x: f32, y: f32, canvas: Canvas) {
        if !self.testing || !x.is_finite() || !y.is_finite() {
            return;
        }
        let Some(finger) = self.preview.fingers.get_mut(&id) else {
            return;
        };
        if let Some(stick) = &mut finger.stick {
            stick.update(x, y);
        } else if finger.swipe {
            let target = self.nearest(x, y, canvas, true);
            if let Some(finger) = self.preview.fingers.get_mut(&id) {
                finger.target = target;
            }
        }
    }
}
