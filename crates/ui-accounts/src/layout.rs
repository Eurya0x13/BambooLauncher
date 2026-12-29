//! One character, one account switcher and one management panel on every screen.
//! All dimensions here are logical, after safe insets and the user's scale.
use bamboo_design::design_system::tokens::*;

/// Enough room for both library headings and one complete row of each.
pub fn minimum_pair_height() -> f32 {
    let heading = f32::from(BUTTON_SMALL + SPACE_S1);
    let row = MEASURE_WARDROBE_CELL_SHORT + logical::SPACE_S2;

    2. * (heading + row) + logical::SPACE_S2
}

fn columns(width: f32) -> (f32, f32, f32) {
    let stacked = width < BREAKPOINT_ACCOUNT_SPLIT;
    let panel = if stacked {
        width
    } else if width < BREAKPOINT_ACCOUNT_COMPACT {
        (width * 0.47).clamp(MEASURE_ACCOUNT_LIST_MIN, MEASURE_ACCOUNT_LIST_IDEAL)
    } else {
        (width * 0.324).clamp(MEASURE_ACCOUNT_LIST_IDEAL, MEASURE_ACCOUNT_LIST_MAX)
    };
    let gutter = if width < BREAKPOINT_ACCOUNT_COMPACT {
        logical::SPACE_S6
    } else {
        logical::SPACE_S4
    };
    let left = if stacked {
        width
    } else {
        width - panel - gutter
    };
    let identity = (left * 0.5).min(MEASURE_ACCOUNT_IDENTITY);
    (left, identity, panel)
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub stacked: bool,
    pub compact: bool,
    pub top: f32,
    pub panel: f32,
    pub panel_height: f32,
    pub left: f32,
    pub preview: f32,
    pub identity: f32,
    pub figure: f32,
    pub figure_left: f32,
    pub figure_bottom: f32,
    pub strip: f32,
}

impl Layout {
    pub fn new(width: f32, height: f32) -> Self {
        use bamboo_design::design_system::tokens::logical as l;

        let (left, identity, panel) = columns(width);
        let stacked = width < BREAKPOINT_ACCOUNT_SPLIT;
        let compact = width < BREAKPOINT_ACCOUNT_COMPACT || height < BREAKPOINT_ACCOUNT_SHORT;
        let top = if compact { l::SPACE_S2 } else { l::SPACE_S4 };
        let bottom = if compact { l::SPACE_S2 } else { l::SPACE_S8 };
        let room = (height - top - bottom).max(1.);
        let preview = if stacked {
            MEASURE_ACCOUNT_STACK_PREVIEW
        } else {
            room
        };
        let strip = if compact {
            l::METRIC_ACCOUNT_ROW
        } else {
            MEASURE_ACCOUNT_STRIP
        };
        let above = (preview - strip).max(1.);
        // The body occupies the middle half. Its transparent margins may overlap
        // the identity, but the portrait never reaches under the account strip.
        let gap = (left - identity).max(1.);
        let figure = above.min(gap * 1.45).min(MEASURE_ACCOUNT_PORTRAIT_MAX);
        let figure_bottom = strip + (above - figure) * 0.5;
        let center = identity + gap * 0.5;
        let panel_height = if stacked {
            // Reserve the actual compact wardrobe, including its fixed actions.
            // A height breakpoint would force scrolling even when both rows already fit.
            let footer = f32::from(BUTTON_MEDIUM + SPACE_S1 + SPACE_S3 * 2.);
            (room - preview - l::SPACE_S3).max(minimum_pair_height() + footer)
        } else {
            room
        };

        Self {
            stacked,
            compact,
            top,
            panel,
            panel_height,
            left,
            preview,
            identity,
            figure,
            figure_left: center - figure / 2.,
            figure_bottom,
            strip,
        }
    }

    /// Reserve both actions, then share spare space between visible names.
    pub fn slots(self, controls: f32, total: usize) -> (usize, f32) {
        use bamboo_design::design_system::tokens::logical as l;

        let gap = l::SPACE_S2;
        let free = (self.left - controls - 2. * (l::SPACE_S3 + gap)).max(0.);
        let capacity = |item: f32| total.min(((free + gap) / (item + gap)).floor() as usize);
        if free < MEASURE_ACCOUNT_SLOT {
            return (capacity(l::SPACE_S10), l::SPACE_S10);
        }

        let count = capacity(MEASURE_ACCOUNT_SLOT);
        let head = if self.compact {
            l::METRIC_AVATAR_SMALL
        } else {
            l::METRIC_TILE_ART
        };
        let ideal = head + l::METRIC_ACCOUNT_NAME + l::ICON_SMALL + 2. * (l::SPACE_S3 + gap);
        let available = (free + gap) / count.max(1) as f32 - gap;

        (count, available.min(ideal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_and_panel_fit_the_same_safe_area_on_both_platforms() {
        for w in [
            262., 320., 540., 551., 552., 670., 724., 920., 1100., 1360., 1960.,
        ] {
            for h in [214., 265., 306., 444., 800., 1200.] {
                let layout = Layout::new(w, h);
                assert!(layout.figure > 0.);
                assert!(layout.identity > 0. && layout.identity < layout.left);
                assert!(layout.figure_left + layout.figure * 0.25 >= layout.identity - 1.);
                assert!(layout.figure_left + layout.figure * 0.75 <= layout.left);
                assert!(layout.panel_height > 0.);
                if layout.stacked {
                    assert_eq!(layout.left, w);
                    assert_eq!(layout.panel, w);
                } else {
                    assert!(layout.left + layout.panel <= w - logical::SPACE_S4 + 0.01);
                    assert!(layout.panel >= MEASURE_ACCOUNT_LIST_MIN);
                }
            }
        }
    }

    #[test]
    fn stacked_wardrobe_uses_available_height_before_scrolling() {
        for height in [580., 670., 800.] {
            let layout = Layout::new(370., height);
            let used = layout.top * 2. + layout.preview + logical::SPACE_S3 + layout.panel_height;
            assert!(layout.stacked);
            assert_eq!(used, height);
        }
        let tiny = Layout::new(370., 390.);
        assert!(tiny.panel_height > minimum_pair_height());
    }

    #[test]
    fn portrait_is_centered_between_identity_wardrobe_and_switcher() {
        for (width, height) in [(540., 300.), (820., 356.), (1280., 436.), (1152., 900.)] {
            let layout = Layout::new(width, height);
            let top = layout.preview - layout.figure_bottom - layout.figure;
            let bottom = layout.figure_bottom - layout.strip;
            assert!(bottom >= 0.);
            assert!((top - bottom).abs() < 0.01);
            let center = layout.figure_left + layout.figure * 0.5;
            assert!((center - (layout.left + layout.identity) * 0.5).abs() < 0.01);
        }
    }

    #[test]
    fn short_window_keeps_character_and_switcher_next_to_the_wardrobe() {
        let phone = Layout::new(720., 300.);
        assert!(!phone.stacked && phone.compact);
        assert!(phone.figure > phone.preview * 0.65);
        assert!(phone.slots(150., 3).0 > 0);
        assert_eq!(Layout::new(552., 300.).slots(150., 3).1, logical::SPACE_S10);
        assert!(Layout::new(1360., 800.).slots(180., 1).1 > MEASURE_ACCOUNT_SLOT);
    }

    #[test]
    fn quick_accounts_never_push_out_the_strip_actions() {
        let controls =
            logical::METRIC_ACCOUNT_NAME + f32::from(BUTTON_MEDIUM.max(CONTROL_MIN_TARGET));
        let gap = logical::SPACE_S2;
        for width in [280., 552., 720., 960., 1152., 1360., 1920.] {
            let layout = Layout::new(width, 640.);
            for total in [0, 1, 2, 4, 20] {
                let (count, slot) = layout.slots(controls, total);
                assert!(count <= total);
                let picks = count as f32 * (slot + gap);
                let occupied = 2. * logical::SPACE_S3 + picks + controls + gap;
                assert!(occupied <= layout.left + 0.01);
            }
        }
    }
}
