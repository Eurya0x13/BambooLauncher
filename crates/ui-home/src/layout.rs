//! Shared dimensions for the home scene, launch controls and recent games.
use crate::motion::Slot;
use bamboo_design::design_system::tokens::{HOME_RECENT_TILE_MIN_HEIGHT, logical::*};

// Inverse golden ratio. Keep the scene dominant in a short landscape window.
const HERO_SHARE: f32 = 0.618_034;
const SUMMARY_SHARE: f32 = 0.49;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub inset: f32,
    pub header: f32,
    pub stage: Slot,
    pub wide: Slot,
    pub hero: f32,
    pub desktop_tools: f32,
    pub shelf: f32,
    pub shelf_scale: f32,
    pub footer: bool,
    pub compact: bool,
    pub pocket: bool,
    pub phone: bool,
    pub stacked: bool,
    pub scale: f32,
}

impl Layout {
    pub fn new(width: f32, height: f32, scale: f32) -> Self {
        Self::with_shelf_scale(width, height, scale, scale)
    }

    /// Shelf artwork is measured in logical pixels. Apply the user's zoom once,
    /// independently of density adjustments for surrounding controls.
    pub fn with_shelf_scale(width: f32, height: f32, scale: f32, shelf_scale: f32) -> Self {
        let compact =
            bamboo_design::design_system::tokens::compact_layout(width / scale, height / scale);
        let scale = scale.min((width / 336.).max(0.8));
        let w = width / scale;
        let h = height / scale;
        let pocket = h <= bamboo_design::design_system::tokens::BREAKPOINT_COMPACT_HEIGHT
            || compact && h < 660. && w / h > 1.6;
        // A compact landscape reserves the camera rail next to the summary.
        let phone = compact && pocket && w >= 560. && h >= 284.;
        let stacked = !pocket && w < 715.;
        let inset = if compact {
            bamboo_design::design_system::tokens::compact_gutter(w)
        } else {
            bamboo_design::design_system::tokens::regular_gutter(w)
        };

        // The navigation lives beside the sheet. The page only keeps clear of its corners.
        let header = if compact || h < 780. {
            METRIC_SHEET_TOP_COMPACT
        } else {
            METRIC_SHEET_TOP
        };
        let room = (h - header).max(1.);
        let shelf_scale = if phone {
            shelf_scale.min(height / (METRIC_RECENT_COMPACT_ART_HEIGHT * 4.))
        } else {
            scale
        };
        let ratio = shelf_scale / scale;
        let tools = if pocket {
            SPACE_S9 * ratio
        } else if h < 720. {
            METRIC_RECENT_HEADER_SHORT
        } else {
            METRIC_RECENT_HEADER
        };
        let footer = !pocket && !stacked && h >= 780.;
        let (shelf, foot) = if phone {
            // Budget in shelf units so zoom and landscape density are applied just once.
            // Use the bottom margin first, then resize the tiles within readable limits.
            let budget = (room * (1. - HERO_SHARE) - tools) / ratio;
            let foot = (budget - METRIC_RECENT_COMPACT_ART_HEIGHT).clamp(SPACE_S2, SPACE_S5);
            let shelf = (budget - foot).clamp(
                f32::from(HOME_RECENT_TILE_MIN_HEIGHT),
                METRIC_RECENT_COMPACT_HEIGHT,
            );
            (shelf * ratio, foot * ratio)
        } else if pocket {
            let shelf = (h / ratio * 0.25).clamp(
                METRIC_RECENT_COMPACT_ART_HEIGHT,
                METRIC_RECENT_COMPACT_HEIGHT,
            );
            (shelf * ratio, SPACE_COMPACT)
        } else {
            let shelf = (h * 0.24).clamp(METRIC_RECENT_ART_HEIGHT, METRIC_RECENT_HEIGHT);
            let foot = if footer {
                METRIC_RECENT_FOOTER
            } else {
                SPACE_S4
            };
            (shelf, foot)
        };
        let available = (room - tools - foot - shelf).max(1.);
        let hero = if stacked || pocket {
            available
        } else {
            available.min(600.)
        };

        let span = w - inset * 2.;
        let right = if stacked {
            span
        } else {
            span * if pocket { 0.5 } else { 0.52 }
        };
        // Reserve the control rail before fitting the projection. The engine
        // must use the same height for drawing, zoom anchors and picking.
        let bottom = if w < 640. && !pocket {
            108.
        } else if pocket {
            48.
        } else if w <= 840. {
            53.
        } else {
            74.
        };

        let stage = if phone {
            // Fit the entire column first. The localized actions may need its lower corner.
            let column = hero + tools;
            let controls = camera_button(hero) + 2. * SPACE_S1;
            let left = inset + span * SUMMARY_SHARE + SPACE_S2;
            let right = w - inset - controls - SPACE_S2;
            let aspect = Slot::HEIGHT_GAIN * crate::terrain::PHONE_EXTENT[0];
            let height = column.min((right - left) / aspect);
            Slot {
                x: (left + right - height * aspect) * 0.5 * scale,
                y: (column - height) * 0.5 * scale,
                width: height * aspect * scale,
                height: height * scale,
            }
        } else {
            Slot {
                x: (w - inset - right - if compact && pocket { 11. } else { 0. }) * scale,
                y: 0.,
                width: (right * scale).max(1.),
                height: if stacked { (hero * 0.55).max(1.) } else { hero } * scale,
            }
        };

        Self {
            width,
            height,
            inset: inset * scale,
            header: header * scale,
            stage,
            wide: Slot {
                x: 0.,
                y: 0.,
                width,
                height: ((room - bottom) * scale).max(1.),
            },
            hero: hero * scale,
            desktop_tools: tools * scale,
            shelf: shelf * scale,
            shelf_scale,
            compact,
            pocket,
            phone,
            stacked,
            footer,
            scale,
        }
    }

    /// An empty library has nothing to list, so the scene takes the shelf's rows.
    pub fn without_shelf(mut self) -> Self {
        if self.pocket || self.stacked {
            return self;
        }

        self.hero = (self.height - self.header).max(1.);
        self.stage.height = self.hero;
        self.desktop_tools = 0.;
        self.shelf = 0.;
        self.footer = false;
        self
    }

    pub fn inner(self) -> f32 {
        self.width - self.inset * 2.
    }

    pub fn summary_width(self) -> f32 {
        if self.stacked {
            self.inner()
        } else {
            self.inner() * SUMMARY_SHARE
        }
    }

    /// Reserve space for the create button across the entire orbit.
    /// The hit targets stay full height and never follow the current camera angle.
    pub fn with_recent_actions(mut self, width: f32) -> Self {
        let s = self.shelf_scale;
        let gap = SPACE_S1 * s;
        let left = self.width - self.inset - width;
        if !self.phone || self.stage.x + self.stage.width + gap <= left {
            return self;
        }

        let row_center = self.hero + self.desktop_tools * 0.5;
        let limit = row_center - ICON_COMPACT * s * 0.5 - gap;
        if self.stage.y + self.stage.height > limit {
            let height = self.stage.height.min(limit);
            let width = self.stage.width * height / self.stage.height;
            self.stage.x += (self.stage.width - width) * 0.5;
            self.stage.y = limit - height;
            self.stage.width = width;
            self.stage.height = height;
        }
        self
    }

    pub fn phone_camera_button(self) -> f32 {
        camera_button(self.hero / self.scale) * self.scale
    }

    pub fn headline(self) -> f32 {
        let w = self.width / self.scale;
        let h = self.height / self.scale;
        let size = if self.phone {
            (h * 0.097).clamp(27., 44.)
        } else if self.pocket {
            (w * 0.055).min(h * 0.125).clamp(28., 59.)
        } else if self.stacked {
            (w * 0.106).clamp(32., 54.)
        } else {
            (w * 0.056).clamp(42., 92.)
        };
        size * self.scale
    }
}

fn camera_button(hero: f32) -> f32 {
    (hero / 3.5).min(METRIC_CONTROL_ART)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_bottom(m: Layout) -> f32 {
        if m.phone {
            m.hero + m.desktop_tools
        } else {
            m.hero
        }
    }

    #[test]
    fn desktop_scene_and_shelf_share_the_page_edges() {
        for (width, scale, edge) in [
            (1280., 1., 40.),
            (1301., 1., 40.),
            (1600., 1.25, 50.),
            (1920., 1., 80.),
        ] {
            for height in [720., 1030.] {
                let m = Layout::new(width, height, scale);
                assert_eq!(m.inset, edge);
                assert_eq!(m.inner(), width - edge * 2.);
                let right = m.stage.x + m.stage.width;
                assert!((right - (width - edge)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn empty_library_gives_the_shelf_to_the_scene() {
        for (w, h) in [(1280., 900.), (1600., 1000.)] {
            let m = Layout::new(w, h, 1.).without_shelf();
            assert_eq!(m.header + m.hero, h);
            assert_eq!(m.stage.height, m.hero);
            assert_eq!(m.shelf, 0.);
        }
    }

    #[test]
    fn phone_scene_clears_the_summary_controls_and_shelf() {
        for width in [560., 640., 699., 700., 773., 900.] {
            for height in [284., 320., 360., 420., 560.] {
                let m = Layout::new(width, height, 1.);
                let controls = m.phone_camera_button() + 2. * SPACE_S1;
                let left = m.inset + m.summary_width();
                let right = width - m.inset - controls;
                assert!(m.phone);
                assert!(m.stage.x >= left + SPACE_S2 - 0.01);
                assert!(m.stage.x + m.stage.width <= right - SPACE_S2 + 0.01);
                assert!((m.stage.center()[0] - (left + right) * 0.5).abs() < 0.01);
                assert!(m.stage.y >= 0.);
                assert!(m.stage.y + m.stage.height <= scene_bottom(m) + 0.01);
                assert!(m.stage.width + 0.01 >= m.stage.span() * crate::terrain::PHONE_EXTENT[0]);
            }
        }
    }

    #[test]
    fn short_landscape_gives_the_scene_at_least_the_golden_share() {
        for (width, height) in [(782., 358.), (800., 360.), (844., 390.)] {
            let density = bamboo_design::design_system::tokens::landscape_density(width, height);
            let m = Layout::with_shelf_scale(width, height, density, 1.);
            let room = height - m.header;
            assert!(m.phone);
            assert!(m.hero / room >= HERO_SHARE - 0.001);
            assert!((m.stage.height - scene_bottom(m)).abs() < 0.01);
        }
    }

    #[test]
    fn recent_actions_clear_the_whole_orbit_without_moving_the_hit_row() {
        for (w, h) in [(600., 300.), (782., 358.), (844., 390.), (1280., 480.)] {
            let density = bamboo_design::design_system::tokens::landscape_density(w, h);
            let base = Layout::with_shelf_scale(w, h, density, 1.);
            let m = base.with_recent_actions(60.);
            assert_eq!(m.hero, base.hero);
            assert_eq!(m.desktop_tools, base.desktop_tools);
            assert!((m.stage.center()[0] - base.stage.center()[0]).abs() < 0.01);
            assert!(m.stage.y >= 0.);

            let gap = SPACE_S1 * m.shelf_scale;
            let top = m.hero + m.desktop_tools * 0.5 - ICON_COMPACT * 0.5 * m.shelf_scale;
            let above = m.stage.y + m.stage.height <= top - gap + 0.01;
            let beside = m.stage.x + m.stage.width + gap <= m.width - m.inset - 60. + 0.01;
            assert!(above || beside || !m.phone);
        }
    }

    #[test]
    fn short_landscape_keeps_tiles_readable_at_zoom_limits() {
        for zoom in [0.9, 1., 1.25] {
            for height in [284., 300., 358., 420., 480.] {
                let density = bamboo_design::design_system::tokens::landscape_density(844., height);
                let m = Layout::with_shelf_scale(844., height, density * zoom, zoom);
                if !m.phone {
                    continue;
                }
                let bottom = height - m.header - m.hero - m.desktop_tools - m.shelf;
                assert!(bottom >= SPACE_S2 * m.shelf_scale - 0.01);
                assert!(bottom <= SPACE_S5 * m.shelf_scale + 0.01);
                assert!(m.shelf + 0.01 >= f32::from(HOME_RECENT_TILE_MIN_HEIGHT) * m.shelf_scale);
                assert!(m.shelf <= METRIC_RECENT_COMPACT_HEIGHT * m.shelf_scale + 0.01);
                assert!(m.stage.y + m.stage.height <= scene_bottom(m) + 0.01);
            }
        }
    }

    #[test]
    fn resizing_reflows_the_same_home_without_overlapping_recent_actions() {
        for (w, h) in [(600., 300.), (800., 360.), (1280., 480.), (1440., 900.)] {
            let density = bamboo_design::design_system::tokens::landscape_density(w, h);
            let layout = Layout::with_shelf_scale(w, h, density, 1.);
            assert_eq!(layout.compact, h <= 480.);
            assert!(layout.stage.y + layout.stage.height <= scene_bottom(layout) + 0.01);
        }
        assert!(!Layout::new(960., 680., 1.).compact);
        assert!(Layout::new(960., 680., 1.25).compact);
    }

    #[test]
    fn scene_and_shelf_fit_after_system_insets() {
        for (w, h) in [
            (1440., 900.),
            (1280., 480.),
            (844., 390.),
            (760., 337.),
            (390., 794.),
        ] {
            for s in [0.9, 1., 1.25] {
                let m = Layout::new(w, h, s);
                assert!(m.header + m.hero + m.desktop_tools + m.shelf <= h + 0.01);
                assert!(m.stage.x >= 0.);
                assert!(m.stage.x + m.stage.width <= w);
                assert!(m.stage.y + m.stage.height <= scene_bottom(m) + 0.01);
            }
        }
        let phone = Layout::new(774., 360., 1.);
        assert!(phone.phone && phone.pocket);
        assert_eq!(phone.header, METRIC_SHEET_TOP_COMPACT);
        assert!(phone.shelf >= METRIC_RECENT_COMPACT_ART_HEIGHT);
        assert!(phone.shelf <= METRIC_RECENT_COMPACT_HEIGHT);
        assert_eq!(phone.stage.height, scene_bottom(phone));
        assert!((phone.headline() - 35.).abs() < 1.);
        let bottom = scene_bottom(phone);
        assert!((phone.stage.y + phone.stage.height - bottom).abs() < 0.01);
        let [_, y] = phone.stage.center();
        let projected = phone.stage.span() * crate::terrain::PHONE_EXTENT[0];
        assert!((y - bottom * 0.5).abs() < 1.);
        assert!((phone.stage.width - projected).abs() < 0.01);
        assert!(!Layout::new(1280., 720., 1.).phone);
        assert!(!Layout::new(360., 774., 1.).phone);
    }
}
