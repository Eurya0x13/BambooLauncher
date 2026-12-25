//! Space is allocated to the scene only after reserving the interactive rows.
use crate::motion::Slot;
use bamboo_design::design_system::tokens::{HOME_RECENT_MIN_SLOTS, TEXT_CAPTION, logical};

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
    pub footer: bool,
    pub pocket: bool,
    pub phone: bool,
    pub stacked: bool,
    pub scale: f32,
}

impl Layout {
    pub fn new(width: f32, height: f32, scale: f32, touch: bool) -> Self {
        let scale = scale.min((width / 336.).max(0.8));
        let w = width / scale;
        let h = height / scale;
        let pocket = h <= 560. || touch && h < 660. && w / h > 1.6;
        // The landscape shelf has a dedicated header and room for version labels.
        let phone = touch && pocket && w >= 560. && h >= 284.;
        let stacked = !pocket && w < 715.;
        let inset = if !touch {
            bamboo_design::design_system::tokens::desktop_gutter(w)
        } else if pocket || stacked {
            (w * 0.033).clamp(14., 38.)
        } else {
            (w * 0.06).clamp(28., 104.).max((w - 1600.) * 0.5)
        };

        let header = if phone {
            44.
        } else if pocket {
            (h * 0.119).clamp(44., 57.)
        } else if stacked || h < 780. {
            58.
        } else {
            73.
        };
        let room = (h - header).max(1.);
        let tools = if phone {
            36.
        } else if pocket {
            0.
        } else if h < 720. {
            56.
        } else {
            68.
        };
        let footer = !pocket && !stacked && h >= 780.;
        let foot = if phone {
            (h - 340.).clamp(logical::SPACE_S2, logical::SPACE_S4)
        } else if footer {
            82.
        } else if pocket {
            10.
        } else {
            16.
        };
        let shelf = if pocket {
            // Both compact layouts reserve the same thumbnail row. A second line
            // costs only its line height, independent of the display aspect ratio.
            let version = if phone {
                f32::from(TEXT_CAPTION.line_height)
            } else {
                0.
            };
            (h * 0.2125 + version).clamp(76., 119. + version)
        } else if stacked {
            (h * 0.19).clamp(116., 173.)
        } else {
            (h * 0.24).clamp(135., 260.)
        };
        let available = (room - tools - foot - shelf).max(1.);
        let hero = if stacked || pocket {
            available
        } else {
            available.min((h * 0.51).clamp(365., 600.))
        };
        let shelf = if !pocket && !stacked {
            (room - tools - foot - hero).min(285.)
        } else {
            shelf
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

        // The title row leaves the middle of the page free for the island. Constrain
        // the live slot, rather than shrinking the camera inside a wide empty frame.
        let stage = if phone {
            // Keep the projection next to the title. Spare width belongs to the
            // right-aligned recent actions, not to the camera's touch target.
            let controls = if w >= 700. { 76. } else { 40. };
            let left = inset + span * 0.49 + logical::SPACE_S2;
            let right = w - inset - controls - logical::SPACE_S2;
            let aspect = Slot::HEIGHT_GAIN * crate::terrain::PHONE_EXTENT[0];
            let body = hero + tools;
            let height = body.min((right - left) / aspect);
            Slot {
                x: left * scale,
                y: (body - height) * 0.5 * scale,
                width: height * aspect * scale,
                height: height * scale,
            }
        } else {
            Slot {
                x: (w - inset - right - if touch && pocket { 11. } else { 0. }) * scale,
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
            self.inner() * 0.49
        }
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

    /// Return the visible column count and the number of cells on the scroll track.
    /// Spare cells must never add a swipe or displace the fifth real entry.
    pub fn recent_grid(self, count: usize) -> (usize, usize) {
        let w = self.inner() / self.scale;
        let capacity = if self.phone {
            ((w / 150.).floor() as usize)
                .max(3)
                .min(HOME_RECENT_MIN_SLOTS)
        } else if self.pocket {
            (((w - 129.) / 116.).floor() as usize).max(2)
        } else {
            ((w / 125.).floor() as usize).max(2)
        };
        let columns = capacity.min(count.max(HOME_RECENT_MIN_SLOTS));
        let slots = if count == 0 { 0 } else { columns.max(count) };
        (columns, slots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_slots_fill_one_row_without_manufacturing_extra_pages() {
        let desktop = Layout::new(1440., 900., 1., false);
        let phone = Layout::new(800., 360., 1., true);
        for layout in [desktop, phone] {
            assert_eq!(layout.recent_grid(0).1, 0);
            for count in 1..=4 {
                assert_eq!(layout.recent_grid(count), (4, 4));
            }
        }
        assert_eq!(desktop.recent_grid(5), (5, 5));
        assert_eq!(phone.recent_grid(5), (4, 5));
        let narrow = Layout::new(560., 300., 1., true);
        assert_eq!(narrow.recent_grid(1), (3, 3));
        assert_eq!(narrow.recent_grid(4), (3, 4));
    }

    #[test]
    fn desktop_scene_and_shelf_share_the_page_edges() {
        for (width, scale, edge) in [
            (1280., 1., 40.),
            (1301., 1., 40.),
            (1600., 1.25, 50.),
            (1920., 1., 80.),
        ] {
            for height in [480., 1030.] {
                let m = Layout::new(width, height, scale, false);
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
            let m = Layout::new(w, h, 1., false).without_shelf();
            assert_eq!(m.header + m.hero, h);
            assert_eq!(m.stage.height, m.hero);
            assert_eq!(m.shelf, 0.);
        }
    }

    #[test]
    fn phone_scene_clears_the_summary_controls_and_shelf() {
        for width in [560., 640., 699., 700., 773., 900.] {
            for height in [284., 320., 360., 420., 560.] {
                let m = Layout::new(width, height, 1., true);
                let controls = if width >= 700. { 76. } else { 40. };
                assert!(m.phone);
                assert!(m.stage.x >= m.inset + m.summary_width() - 0.01);
                assert!(m.stage.x + m.stage.width <= width - m.inset - controls + 0.01);
                assert!(m.stage.y >= 0.);
                assert!(m.stage.y + m.stage.height <= m.hero + m.desktop_tools + 0.01);
                assert!(m.stage.width + 0.01 >= m.stage.span() * crate::terrain::PHONE_EXTENT[0]);
            }
        }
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
                let m = Layout::new(w, h, s, true);
                assert!(m.header + m.hero + m.desktop_tools + m.shelf <= h);
                assert!(m.stage.x >= 0.);
                assert!(m.stage.x + m.stage.width <= w);
                assert!(m.stage.y + m.stage.height <= m.hero + m.desktop_tools + 0.01);
            }
        }
        let phone = Layout::new(774., 360., 1., true);
        assert_eq!(phone.recent_grid(4), (4, 4));
        assert!(phone.phone && phone.pocket);
        assert_eq!(phone.header, 44.);
        let pc = Layout::new(774., 360., 1., false);
        assert_eq!(phone.shelf - pc.shelf, f32::from(TEXT_CAPTION.line_height));
        assert!(phone.stage.height >= pc.stage.height * 0.89);
        assert!((phone.headline() - 35.).abs() < 1.);
        let bottom = phone.hero + phone.desktop_tools;
        assert!((phone.stage.y + phone.stage.height - bottom).abs() < 0.01);
        let [x, y] = phone.stage.center();
        let left = phone.inset + phone.summary_width();
        let projected = phone.stage.span() * crate::terrain::PHONE_EXTENT[0];
        assert!((x - left - logical::SPACE_S2 - projected * 0.5).abs() < 0.01);
        assert!((y - bottom * 0.5).abs() < 1.);
        assert!(phone.stage.width >= 225.);
        assert!(phone.stage.x + phone.stage.width <= phone.width - phone.inset - 76.);
        assert!(phone.stage.x >= phone.inset + phone.summary_width());
        assert!(!Layout::new(774., 360., 1., false).phone);
        assert!(!Layout::new(360., 774., 1., true).phone);
    }
}
