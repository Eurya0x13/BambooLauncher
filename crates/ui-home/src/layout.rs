//! Space is allocated to the scene only after reserving the interactive rows.
use crate::motion::Slot;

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
    pub stacked: bool,
    pub scale: f32,
}

impl Layout {
    pub fn new(width: f32, height: f32, scale: f32, touch: bool) -> Self {
        let scale = scale.min((width / 336.).max(0.8));
        let w = width / scale;
        let h = height / scale;
        let pocket = h <= 560. || touch && h < 660. && w / h > 1.6;
        let stacked = !pocket && w < 715.;
        let inset = if !touch {
            bamboo_design::design_system::tokens::desktop_gutter(w)
        } else if pocket || stacked {
            (w * 0.033).clamp(14., 38.)
        } else {
            (w * 0.06).clamp(28., 104.).max((w - 1600.) * 0.5)
        };

        let header = if pocket {
            (h * 0.119).clamp(44., 57.)
        } else if stacked || h < 780. {
            58.
        } else {
            73.
        };
        let room = (h - header).max(1.);
        let tools = if pocket {
            0.
        } else if h < 720. {
            56.
        } else {
            68.
        };
        let footer = !pocket && !stacked && h >= 780.;
        let foot = if footer {
            82.
        } else if pocket {
            10.
        } else {
            16.
        };
        let shelf = if pocket {
            (h * 0.2125).clamp(76., 119.)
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
        } else if w <= 840. || h <= 550. {
            53.
        } else {
            74.
        };

        let stage = Slot {
            x: (w - inset - right - if touch && pocket { 11. } else { 0. }) * scale,
            y: 0.,
            width: (right * scale).max(1.),
            height: if stacked { (hero * 0.55).max(1.) } else { hero } * scale,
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
            stacked,
            footer,
            scale,
        }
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
        let size = if self.pocket {
            (w * 0.055).min(h * 0.125).clamp(28., 59.)
        } else if self.stacked {
            (w * 0.106).clamp(32., 54.)
        } else {
            (w * 0.056).clamp(42., 92.)
        };
        size * self.scale
    }

    pub fn columns(self) -> usize {
        let w = self.inner() / self.scale;
        if self.pocket {
            ((w - 128.) / 116.).floor().clamp(2., 5.) as usize
        } else {
            (w / 125.).floor().clamp(2., 5.) as usize
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                assert!(m.stage.y + m.stage.height <= m.hero);
            }
        }
        let phone = Layout::new(844., 390., 1., true);
        assert_eq!(phone.columns(), 5);
        assert!(phone.pocket);
        assert!((phone.hero - 250.).abs() < 2.);
    }
}
