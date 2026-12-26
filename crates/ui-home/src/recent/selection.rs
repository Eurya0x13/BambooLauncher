//! Renderer-independent selection, sampled from the last displayed state.
use super::timing::{FAST, NORMAL, SETTLE};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub ink: f32,
    pub lift: f32,
    pub badge: f32,
    pub stroke: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * (1. + t * (1. - t))
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn arc(t: f32) -> f32 {
    if t < 0.25 {
        smooth(t * 4.)
    } else if t < 0.65 {
        mix(1., -0.105, smooth((t - 0.25) / 0.40))
    } else {
        mix(-0.105, 0., smooth((t - 0.65) / 0.35))
    }
}

impl Pose {
    pub fn rest(active: bool) -> Self {
        let level = if active { 1. } else { 0. };
        Self {
            ink: level,
            lift: 0.,
            badge: level,
            stroke: level,
        }
    }

    pub fn sample(self, active: bool, elapsed: f32, reduced: bool) -> Self {
        let end = Self::rest(active);
        if reduced || elapsed >= SETTLE {
            return end;
        }
        if elapsed <= 0. || self == end {
            return self;
        }

        let fade = 1. - smooth(elapsed / FAST);
        if !active {
            return Self {
                ink: self.ink * (1. - ease(elapsed / NORMAL)),
                lift: self.lift * fade,
                badge: self.badge * (1. - smooth(elapsed / (FAST * 0.55))),
                stroke: self.stroke * (1. - smooth(elapsed / (FAST * 0.45))),
            };
        }

        let arrival = (elapsed / FAST - 0.22).max(0.);
        let pop = if arrival < 0.72 {
            mix(self.badge, 1.09, smooth(arrival / 0.72))
        } else {
            mix(1.09, 1., smooth((arrival - 0.72) / 0.45))
        };

        Self {
            ink: mix(self.ink, 1., ease(elapsed / NORMAL)),
            lift: self.lift * fade + (1. - self.lift.max(0.)) * arc(elapsed / SETTLE),
            badge: pop,
            stroke: mix(self.stroke, 1., smooth((arrival - 0.32) / 0.85)),
        }
    }

    pub fn shift(self, art_height: f32) -> f32 {
        -self.lift * art_height * 0.052
    }
}

/// Each row is a horizontal span from the badge side. Rotate the mask 180° for the lower right.
pub fn edge(ink: f32, row: u32, cols: u32) -> u32 {
    if ink <= 0. || ink >= 1. {
        return if ink <= 0. { 0 } else { cols };
    }
    let wave = [0, 1, 1, 2, 1, 1, 0, 0][row as usize % 8];
    let lag = (row * 3 / 8 + wave) as f32;
    ((cols as f32 + 21.) * ink - lag)
        .round()
        .clamp(0., cols as f32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_idle_drift_no_jump_on_reversal() {
        for active in [false, true] {
            let a = Pose::rest(active);
            let b = Pose::rest(!active);
            for ms in 0..=SETTLE as u32 {
                assert_eq!(a.sample(active, ms as f32, false), a);
                let pose = a.sample(!active, ms as f32, false);
                assert_eq!(pose.sample(active, 0., false), pose);
                assert_eq!(pose.sample(active, SETTLE, false), a);
                assert_eq!(pose.sample(active, 0., true), a);
                assert!((0.0..=1.).contains(&pose.ink));
                assert!((0.0..=1.).contains(&pose.stroke));
                assert!((-0.106..=1.001).contains(&pose.lift));
                assert!((0.0..=1.091).contains(&pose.badge));
            }
            assert_eq!(a.sample(!active, SETTLE, false), b);
        }
    }

    #[test]
    fn every_pixel_changes_once() {
        for cols in [72, 140, 371] {
            for row in 0..50 {
                let mut last = 0;
                for ms in 0..=NORMAL as u32 {
                    let p = Pose::default().sample(true, ms as f32, false);
                    let x = edge(p.ink, row, cols);
                    assert!(x >= last && x <= cols);
                    last = x;
                }
                assert_eq!(last, cols);
            }
        }
    }
}
