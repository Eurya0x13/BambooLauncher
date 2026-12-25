//! The building and its seats belong to the island. The multiplayer camera
//! projects their world coordinates along with the rest of the landscape.
use super::{Camera, Shot, V3};

pub(super) mod presets;

pub const PLACES: usize = 5;
pub const PITCH: f32 = 0.36;
pub const fn seated(slot: usize) -> bool {
    matches!(slot, 1 | 2)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Porch {
    pub places: [V3; PLACES],
    pub mirrored: bool,
    pub spacing: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portrait {
    /// Projected feet or bench contacts, in logical pixels of the live frame.
    pub places: [[f32; 2]; PLACES],
    /// One seat interval in logical pixels.
    pub spacing: f32,
}

impl Porch {
    pub(super) fn from_markers(data: [f32; 17]) -> Self {
        Self {
            places: std::array::from_fn(|i| [data[i * 3], data[i * 3 + 1], data[i * 3 + 2]]),
            mirrored: data[15] != 0.,
            spacing: data[16],
        }
    }

    pub(super) fn camera(&self, close: f32) -> Camera {
        // Reflection swaps the cabin's front and side around the island diagonal.
        // A slight turn leaves the risers, door reveals and bench depth visible.
        let front = if self.mirrored {
            0.236
        } else {
            std::f32::consts::FRAC_PI_2 - 0.236
        };
        let wide = Shot::Panorama.camera();

        Camera {
            yaw: wide.yaw + (front - wide.yaw) * close,
            tilt: wide.tilt + (PITCH - wide.tilt) * close,
            weights: [0., 0., close],
            ..wide
        }
    }

    pub(super) fn scale(&self, [w, h]: [f32; 2], wide: f32, close: f32) -> f32 {
        // Leave space for the roof above the group and the steps below. Interpolate
        // distance logarithmically so travelling in either direction feels even.
        let near = (w / 8.65).min(h / 6.1) / self.spacing;
        wide * (near / wide).powf(close)
    }

    /// The three spare components of the camera axes hold a cut plane. Only
    /// foreground objects above the steps can obstruct the view of the guests.
    pub(super) fn foreground(&self, close: f32) -> [f32; 3] {
        if close <= 0. {
            return [0.; 3];
        }

        let [x, y, z] = self.places[0];
        let distance = 4.25 + (1. - close) * 144.;
        if self.mirrored {
            [1., x + distance, z]
        } else {
            [-1., y - distance, z]
        }
    }

    pub(super) fn portrait(&self, scale: f32, project: impl Fn(V3) -> [f32; 2]) -> Portrait {
        // Keep the order seen by the viewer even when the building is mirrored.
        let mut places = self.places.map(project);
        if self.mirrored {
            places.swap(1, 2);
            places.swap(3, 4);
        }
        Portrait {
            places,
            spacing: self.spacing * scale,
        }
    }
}
