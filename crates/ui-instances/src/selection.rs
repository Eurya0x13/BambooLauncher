//! One drag keeps its starting page and paints the same choice into each crossed island.
use crate::rows::Grid;
use bamboo_ui_model::model::ItemId;
use gpui_kit::{Bounds, Pixels, Point, Size};
use std::collections::HashSet;

pub type Island = (ItemId, Bounds<Pixels>);

pub struct Stroke {
    pub grid: Grid,
    pub anchor: usize,
    pub viewport: Size<Pixels>,
    pub origin: ItemId,
    selecting: bool,
    last: Point<Pixels>,
    remaining: Vec<Island>,
}

impl Stroke {
    pub fn begin(
        grid: Grid,
        anchor: usize,
        viewport: Size<Pixels>,
        cells: &[Island],
        origin: ItemId,
        at: Point<Pixels>,
        selected: &mut HashSet<ItemId>,
    ) -> Self {
        let selecting = !selected.remove(&origin);
        if selecting {
            selected.insert(origin);
        }
        Self {
            grid,
            anchor,
            viewport,
            origin,
            selecting,
            last: at,
            remaining: cells
                .iter()
                .copied()
                .filter(|(id, _)| *id != origin)
                .collect(),
        }
    }

    pub fn sweep(&mut self, at: Point<Pixels>, selected: &mut HashSet<ItemId>) -> bool {
        let from = std::mem::replace(&mut self.last, at);
        if at == from {
            return false;
        }
        let before = selected.len();
        self.remaining.retain(|&(id, bounds)| {
            if !crosses(from, at, bounds) {
                return true;
            }
            if self.selecting {
                selected.insert(id);
            } else {
                selected.remove(&id);
            }
            false
        });
        selected.len() != before
    }
}

// Intersect the two coordinate intervals of the line segment with the actual
// visible rectangle. A sparse stream can skip multiple cards between two moves.
fn crosses(from: Point<Pixels>, to: Point<Pixels>, bounds: Bounds<Pixels>) -> bool {
    let mut enter = 0_f32;
    let mut exit = 1_f32;
    for (start, end, low, high) in [
        (from.x, to.x, bounds.left(), bounds.right()),
        (from.y, to.y, bounds.top(), bounds.bottom()),
    ] {
        if high <= low {
            return false;
        }
        if start == end {
            if start < low || start >= high {
                return false;
            }
            continue;
        }
        let a = f32::from(low - start) / f32::from(end - start);
        let b = f32::from(high - start) / f32::from(end - start);
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
    }
    enter < exit
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn start(selected: &mut HashSet<ItemId>) -> Stroke {
        let cells = [(1, 0., 0.), (2, 100., 0.), (3, 200., 0.), (5, 100., 100.)]
            .map(|(id, x, y)| (id, Bounds::new(at(x, y), size(px(80.), px(80.)))));
        Stroke::begin(
            Grid::new([680., 320.], true, false, true, 13),
            5,
            size(px(800.), px(360.)),
            &cells,
            1,
            at(40., 40.),
            selected,
        )
    }

    #[test]
    fn a_sparse_move_visits_the_intermediate_cards_once_and_keeps_the_start_page() {
        let mut picked = HashSet::new();
        let mut stroke = start(&mut picked);
        assert_eq!(picked, HashSet::from([1]));
        let page = stroke.grid.range(stroke.anchor, 13);
        assert!(stroke.sweep(at(240., 40.), &mut picked));
        assert_eq!(picked, HashSet::from([1, 2, 3]));
        assert!(!stroke.sweep(at(40., 40.), &mut picked));
        assert!(!stroke.sweep(at(40., 40.), &mut picked));
        assert!(stroke.sweep(at(140., 140.), &mut picked));
        assert_eq!(picked, HashSet::from([1, 2, 3, 5]));
        assert_eq!(stroke.grid.range(stroke.anchor, 13), page);
    }

    #[test]
    fn holding_a_checked_item_erases_instead_of_toggling_every_crossing() {
        let mut picked = HashSet::from([1, 3, 99]);
        let mut stroke = start(&mut picked);
        assert_eq!(picked, HashSet::from([3, 99]));
        assert!(stroke.sweep(at(310., 40.), &mut picked));
        assert!(!stroke.sweep(at(40., 40.), &mut picked));
        assert_eq!(picked, HashSet::from([99]));
        let mut add = start(&mut picked);
        assert!(add.sweep(at(145., 44.), &mut picked));
        assert_eq!(picked, HashSet::from([1, 2, 99]));
    }

    #[test]
    fn gaps_and_clipped_islands_do_not_move_the_selection() {
        let mut picked = HashSet::new();
        let mut stroke = start(&mut picked);
        assert!(!stroke.sweep(at(40., 90.), &mut picked));
        assert!(!stroke.sweep(at(310., 90.), &mut picked));
        assert_eq!(picked, HashSet::from([1]));
        let clipped = Bounds::new(at(110., 50.), size(px(60.), px(0.)));
        assert!(!crosses(at(120., 0.), at(120., 100.), clipped));
    }
}
