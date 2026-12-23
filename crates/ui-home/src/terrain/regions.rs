//! Panel interiors are safe to skip once the page and camera are stationary.
//! Keep the title bar, outer margins and the entire space between panels live.
use crate::motion::Slot;

pub(super) type Rect = [u32; 4];

pub(super) struct Regions {
    pub hidden: Vec<Rect>,
    pub visible: Vec<Rect>,
}

impl Regions {
    pub fn new([w, h]: [u32; 2], panels: [Option<Slot>; 2]) -> Self {
        let mut hidden = Vec::new();
        let mut visible = Vec::new();
        let mut cursor = 0;
        let mut band = None;

        // Normalized panel coordinates are relative to the clipped viewport.
        for panel in panels.into_iter().flatten() {
            let x = (panel.x * w as f32).ceil() as u32;
            let y = (panel.y * h as f32).ceil() as u32;
            let right = ((panel.x + panel.width) * w as f32).floor() as u32;
            let bottom = ((panel.y + panel.height) * h as f32).floor() as u32;

            if right <= x || bottom <= y || x < cursor || right > w || bottom > h {
                continue;
            }

            if let Some(range) = band {
                if range != (y, bottom) {
                    continue;
                }
            } else {
                band = Some((y, bottom));
                if y > 0 {
                    visible.push([0, 0, w, y]);
                }
                if bottom < h {
                    visible.push([0, bottom, w, h - bottom]);
                }
            }

            if x > cursor {
                visible.push([cursor, y, x - cursor, bottom - y]);
            }
            hidden.push([x, y, right - x, bottom - y]);
            cursor = right;
        }

        let (y, bottom) = band.unwrap_or((0, h));
        if cursor < w {
            visible.push([cursor, y, w - cursor, bottom - y]);
        }

        Self { hidden, visible }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_strips_and_cached_panels_cover_each_pixel_once() {
        let panel = |x| {
            Some(Slot {
                x,
                y: 0.13,
                width: 0.32,
                height: 0.79,
            })
        };

        for panels in [
            [None, None],
            [None, panel(0.61)],
            [panel(0.04), panel(0.61)],
        ] {
            let regions = Regions::new([127, 97], panels);
            let mut counts = [[0; 127]; 97];

            assert_eq!(regions.hidden.len(), panels.iter().flatten().count());
            for [x, y, w, h] in regions.visible.iter().chain(&regions.hidden).copied() {
                for row in y..y + h {
                    for col in x..x + w {
                        counts[row as usize][col as usize] += 1;
                    }
                }
            }

            assert!(counts.iter().flatten().all(|count| *count == 1));
            assert!(
                regions
                    .visible
                    .iter()
                    .any(|[x, _, w, _]| *x <= 63 && x + w > 63)
            );
        }
    }
}
