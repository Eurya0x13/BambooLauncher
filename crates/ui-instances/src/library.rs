//! The touch toolbar, measured inside the page in unscaled layout units.
use bamboo_design::design_system::tokens::*;

/// Scopes on the left, search, filters and create on the right.
#[derive(Clone, Copy, Debug)]
pub struct TouchBar {
    /// The scope tabs take their own row above the actions.
    pub stacked: bool,
    pub scope_width: f32,
    content: f32,
    actions: f32,
}

impl TouchBar {
    const GAP: f32 = logical::SPACE_S2;

    /// Title includes the gap before the tabs. Only the second row regains the full width.
    pub fn new(content: f32, title: f32, tabs: f32, actions: f32) -> Self {
        let remaining = content - title;
        let stacked = tabs + Self::GAP + actions > remaining;
        let scope_width = if stacked {
            remaining
        } else {
            remaining - actions - Self::GAP
        };
        Self {
            stacked,
            scope_width: scope_width.max(1.),
            content: if stacked { content } else { remaining },
            actions,
        }
    }

    /// The back button replaces search. Drop the funnel and leave a gap before create.
    pub fn search(self) -> (f32, bool) {
        let icon = f32::from(BUTTON_MEDIUM);
        let width = self.content - self.actions + icon;
        if width >= logical::METRIC_TOOLBAR_SEARCH_MIN {
            (width, true)
        } else {
            ((self.content - icon - Self::GAP).max(1.), false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Approximate widths of the tabs and the actions, in Chinese and in English.
    const LABELS: [(f32, f32); 2] = [(190., 240.), (220., 284.)];

    #[test]
    fn search_replaces_the_funnel_and_keeps_two_standard_gaps() {
        let icon = f32::from(BUTTON_MEDIUM);
        let create = 126.;
        let gap = logical::SPACE_S2;
        let actions = create + 2. * (icon + gap);
        let min = logical::METRIC_TOOLBAR_SEARCH_MIN;
        let width = min + icon + create + 2. * gap;
        assert_eq!(TouchBar::new(width, 0., 0., actions).search(), (min, true));
        let narrow = width - 1.;
        assert_eq!(
            TouchBar::new(narrow, 0., 0., actions).search(),
            (narrow - icon - gap, false)
        );
    }

    #[test]
    fn reference_phone_keeps_the_toolbar_on_one_row() {
        for (tabs, actions) in LABELS {
            let bar = TouchBar::new(680., 112., tabs, actions);
            let (search, create) = bar.search();

            assert!(!bar.stacked);
            assert!(create && search >= logical::METRIC_TOOLBAR_SEARCH_MIN);
        }
    }

    #[test]
    fn only_wrap_when_the_title_and_controls_no_longer_fit() {
        let title = 96.;
        let tabs = 208.;
        let actions = 240.;
        let width = title + tabs + actions + TouchBar::GAP;
        let exact = TouchBar::new(width, title, tabs, actions);
        assert!(!exact.stacked);
        assert_eq!(exact.scope_width, tabs);
        let smaller = TouchBar::new(width - 1., title, tabs, actions);
        assert!(smaller.stacked);
        assert_eq!(smaller.scope_width, width - 1. - title);
    }

    #[test]
    fn narrow_pages_stack_the_scopes_and_keep_the_search_field() {
        for (tabs, actions) in LABELS {
            let bar = TouchBar::new(280., 112., tabs, actions);
            let (search, create) = bar.search();

            assert!(bar.stacked && !create);
            assert!(search > 200.);
        }
    }
}
