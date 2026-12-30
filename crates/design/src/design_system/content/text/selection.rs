//! Picker surfaces and their labels sample one set of visibility springs.
//! The picker owns fractional press geometry and measures before laying out its row.
use super::*;
use gpui_kit::{Bounds, ShapedLine};
use std::rc::Rc;

#[derive(Clone)]
pub struct SelectionFrame(Rc<Layers>, f32);

impl SelectionFrame {
    pub fn sample(
        id: &'static str,
        label: SharedString,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let key = (ElementId::from(id), "picker-text");
        let state = window.use_keyed_state(key, cx, |_, _| RefCell::new(Rc::<Layers>::default()));
        let mut layers = state.read(cx).borrow_mut();
        let snap = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        Rc::make_mut(&mut layers).update(&label, Mode::Selection(index), Instant::now(), snap);
        Self(layers.clone(), window.scale_factor())
    }

    pub fn current(&self) -> &SharedString {
        &self.0.slots.iter().find(|slot| !slot.leaving).unwrap().text
    }

    pub fn width(&self, measure: impl Fn(&str) -> f32) -> f32 {
        let mut sum = 0.;
        let mut total = 0.;
        for slot in &self.0.slots {
            let weight = slot.layer.frame.position.clamp(0., 1.);
            sum += measure(&slot.text) * weight;
            total += weight;
        }
        if total > 0.001 {
            sum / total
        } else {
            measure(self.current())
        }
    }

    /// Press is applied to the shaped line by the caller. Never scale the text for a value change.
    pub fn lines(&self, height: Pixels, unit: f32) -> impl Iterator<Item = SelectionLine> + '_ {
        self.0.slots.iter().filter_map(move |slot| {
            let pose = slot.pose(
                Mode::Selection(self.0.index),
                Instant::now(),
                height,
                unit,
                self.1,
            );
            (pose.alpha > 0.001).then(|| SelectionLine {
                text: slot.text.clone(),
                surface: slot.surface.clone(),
                pose,
                unit,
            })
        })
    }

    pub fn tick(&self) -> Option<impl IntoElement + use<>> {
        self.0.running().then(animation_frame)
    }
}

pub struct SelectionLine {
    pub text: SharedString,
    surface: TextLayer,
    pose: Pose,
    unit: f32,
}

impl SelectionLine {
    pub fn opacity(&self) -> f32 {
        self.pose.alpha
    }

    pub fn paint(
        self,
        line: ShapedLine,
        mut bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        bounds.origin.y += self.pose.y;
        let frame = BlurFrame {
            color: window.text_style().color,
            zoom: 1.,
            sigma: px(self.pose.blur),
            max_sigma: px(blur::max_sigma(
                SUBTLE_BLUR,
                self.unit,
                window.scale_factor(),
            )),
        };
        if self.pose.blur > 0.
            && self
                .surface
                .paint(&line, bounds, frame, window, cx)
                .is_some()
        {
            return;
        }
        let _ = line.paint(
            bounds.origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample(layers: &mut Layers, index: usize, time: Instant, snap: bool) {
        let value = ["A", "Long", "Medium"][index].into();
        layers.update(&value, Mode::Selection(index), time, snap);
    }

    fn width(layers: &Layers) -> f32 {
        SelectionFrame(Rc::new(layers.clone()), 1.).width(|text| text.len() as f32)
    }

    #[test]
    fn width_tracks_both_text_layers_and_settles_at_the_current_value() {
        let start = Instant::now();
        let mut layers = Layers::default();
        sample(&mut layers, 0, start, false);
        assert_eq!(width(&layers), 1.);
        let now = start + Duration::from_secs(5);
        sample(&mut layers, 1, now, false);
        assert_eq!(width(&layers), 1.);
        let mid = now + Duration::from_millis(40);
        sample(&mut layers, 1, mid, false);
        let before = width(&layers);
        assert!(before > 1. && before < 4.);
        sample(&mut layers, 0, mid, false);
        assert_eq!(width(&layers), before);
        sample(&mut layers, 1, mid, true);
        assert_eq!(width(&layers), 4.);
    }

    #[test]
    fn interrupting_with_a_third_value_preserves_motion_and_paint_order() {
        let now = Instant::now();
        let mid = now + Duration::from_millis(60);
        let mut layers = Layers::default();
        sample(&mut layers, 0, now, false);
        sample(&mut layers, 1, now, false);
        sample(&mut layers, 1, mid, false);
        let mut uninterrupted = layers.clone();
        let before = layers.slots[1].shift.frame;
        assert!(before.velocity < 0.);
        sample(&mut layers, 2, mid, false);
        assert_eq!(layers.slots.len(), 3);
        assert_eq!(layers.slots[1].shift.frame, before);
        assert_eq!(width(&layers), width(&uninterrupted));
        let later = mid + Duration::from_millis(20);
        sample(&mut uninterrupted, 1, later, false);
        sample(&mut layers, 2, later, false);
        assert_eq!(
            layers.slots[0].layer.frame,
            uninterrupted.slots[0].layer.frame
        );
        let reverse = layers.slots[0].shift.frame;
        let span = width(&layers);
        sample(&mut layers, 0, later, false);
        assert_eq!(layers.slots[0].shift.frame, reverse);
        assert_eq!(width(&layers), span);
        sample(&mut layers, 0, later + Duration::from_secs(2), false);
        assert_eq!(layers.slots.len(), 1);
        assert_eq!(width(&layers), 1.);
        assert!(!layers.running());
    }

    #[test]
    fn immediate_reversal_or_reduced_motion_leaves_only_the_target() {
        let mut layers = Layers::default();
        let now = Instant::now();
        sample(&mut layers, 0, now, false);
        assert!(!layers.running());
        sample(&mut layers, 1, now, false);
        assert!(layers.running());
        sample(&mut layers, 0, now, false);
        assert!(!layers.running());
        sample(&mut layers, 1, now, false);
        let mid = now + Duration::from_millis(30);
        sample(&mut layers, 1, mid, false);
        sample(&mut layers, 2, mid, false);
        assert_eq!(layers.slots.len(), 3);
        sample(&mut layers, 1, mid, true);
        assert!(!layers.running());
        assert_eq!(layers.slots.len(), 1);
        let pose = layers.slots[0].pose(Mode::Selection(1), mid, px(20.), 1., 1.);
        assert_eq!((pose.y, pose.alpha, pose.blur), (px(0.), 1., 0.));
    }

    #[test]
    fn selection_blurs_and_rolls_in_index_order_without_zoom() {
        for (from, to) in [(0, 2), (2, 0)] {
            let mut layers = Layers::default();
            let now = Instant::now();
            let mid = now + Duration::from_millis(85);
            sample(&mut layers, from, now, false);
            sample(&mut layers, to, now, false);
            sample(&mut layers, to, mid, false);
            for slot in &layers.slots {
                let pose = slot.pose(Mode::Selection(to), mid, px(20.), 1., 1.);
                assert_eq!(pose.y > px(0.), (from < to) != slot.leaving);
                assert!(pose.blur > 0. && pose.alpha > 0.);
                assert_eq!(pose.scale, 1.);
            }
        }
    }
}
