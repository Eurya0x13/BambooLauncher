//! Shared row edges keep text and hit targets disjoint at fractional positions.
#[derive(Clone, Copy)]
pub struct Projection {
    pub height: f32,
    pub center: f32,
    pub pitch: f32,
}

pub struct Band {
    pub top: f32,
    pub height: f32,
    pub size: f32,
    pub emphasis: f32,
    pub opacity: f32,
}

impl Projection {
    pub fn new(height: f32) -> Self {
        // A short wheel leaves more rows below the current version.
        let anchor = if height < crate::design_system::tokens::BREAKPOINT_LANDSCAPE_HEIGHT {
            0.31
        } else {
            0.405
        };

        Self {
            height,
            center: (height * anchor).max(32.),
            pitch: (height * 0.174).clamp(36., 69.),
        }
    }

    fn edge(self, rows: f32) -> f32 {
        let offset = 0.46 * rows + 1.12 * (1.08 * rows).tanh();
        self.center + self.pitch * offset
    }

    pub fn band(self, distance: f32) -> Option<Band> {
        let top = self.edge(distance - 0.5);
        let bottom = self.edge(distance + 0.5);
        if bottom <= 0. || top >= self.height {
            return None;
        }

        let height = bottom - top;
        let emphasis = (-2.6 * distance * distance).exp();
        let size = (height * (0.58 + 0.23 * emphasis))
            .max(14.)
            .min(height * 0.82);
        // Fade before the viewport clips a glyph, including at rest.
        let visible = (bottom.min(self.height) - top.max(0.)) / height;
        if visible <= 0.72 {
            return None;
        }
        // Keep full rows exactly opaque instead of rounding the endpoint down.
        let edge = 1. - (1. - visible) / 0.28;
        let opacity = edge * (1. - 0.049 * distance * distance).max(0.08);
        Some(Band {
            top,
            height,
            size,
            emphasis,
            opacity,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_positions_share_edges_and_fit_text_even_at_small_sizes() {
        for height in [64., 85., 120., 200., 300., 396.] {
            let wheel = Projection::new(height);
            for offset in 0..100 {
                let mut bottom: Option<f32> = None;
                for index in -6..=6 {
                    let distance = index as f32 - offset as f32 / 100.;
                    if let Some(row) = wheel.band(distance) {
                        if let Some(y) = bottom {
                            assert!((row.top - y).abs() < 0.001_f32);
                        }
                        assert!(row.size < row.height);
                        bottom = Some(row.top + row.height);
                    }
                }
            }
        }
    }

    #[test]
    fn the_selected_version_stays_whole_above_the_filter_on_short_windows() {
        for height in 64..=120 {
            let wheel = Projection::new(height as f32);
            let selected = wheel.band(0.).unwrap();
            assert!(selected.top >= 0.);
            assert!(selected.top + selected.height <= wheel.height);
            assert_eq!(selected.opacity, 1.);
        }
    }

    #[test]
    fn settled_desktop_wheel_has_no_partial_row_above_search() {
        let wheel = Projection::new(396.);
        assert!(wheel.band(-2.).is_some());
        assert!(wheel.band(-3.).is_none());
        assert!(wheel.band(4.).is_some());
        assert!(wheel.band(5.).is_none());
    }

    #[test]
    fn a_fixed_slot_has_smaller_neighbors_on_both_sides() {
        let wheel = Projection::new(396.);
        let current = wheel.band(0.).unwrap();
        assert!((current.top + current.height * 0.5 - wheel.center).abs() < 0.001);
        for direction in [-1., 1.] {
            let neighbor = wheel.band(direction).unwrap();
            let far = wheel.band(2. * direction).unwrap();
            assert!(neighbor.size < current.size && far.size < neighbor.size);
            assert!(neighbor.opacity < 1. && far.opacity < neighbor.opacity);
        }
    }
}
