use super::{AppShell, Instance, ItemId};
use crate::desktop::{home, model::Library};
use bamboo_ui_home::terrain::World;

/// Use the playable home instance when it matches the filters. Otherwise preview
/// the first playable result in display order without changing the saved selection.
pub(super) fn for_results(
    results: &[(usize, &Instance)],
    current: Option<ItemId>,
    library: &Library,
) -> Option<(usize, ItemId)> {
    results
        .iter()
        .find(|(_, item)| Some(item.id) == current)
        .or_else(|| {
            results
                .iter()
                .find(|(_, item)| home::is_playable(library, item))
        })
        .map(|(index, item)| (*index, item.id))
}

/// A preview never creates a pick. Keep explicit picks until filtered out or replaced.
pub(super) fn retained_pick(
    picked: Option<ItemId>,
    preview: Option<(usize, ItemId)>,
    home: Option<ItemId>,
) -> Option<ItemId> {
    picked.filter(|&id| home == Some(id) && preview.is_some_and(|(_, target)| target == id))
}

impl AppShell {
    pub(super) fn library_preview(&self) -> Option<&Instance> {
        let (index, id) = self.instance_list.preview?;

        self.library
            .instances
            .get(index)
            .filter(|item| item.id == id)
    }

    pub(in crate::desktop) fn library_world(&self) -> World {
        self.library_preview()
            .map(home::landscape)
            .unwrap_or(World::Spruce)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::catalog::Loader;

    fn library() -> Library {
        let mut library = Library::default();
        library.local_game_versions.insert("1.21".into());
        library.home = Some(3);
        for id in 1..=5 {
            let version = if id == 4 { "missing" } else { "1.21" };
            let mut item = Instance::new(id, id.to_string(), version.into(), Loader::Vanilla, None);
            if id != 2 {
                item.directory = Some(id.to_string().into());
            }
            library.instances.push(item);
        }
        library
    }

    #[test]
    fn paging_and_capacity_changes_only_move_the_visible_checkmark() {
        use bamboo_ui_home::recent::{Pose, Selection};
        use std::time::Instant;

        let library = library();
        let rows = [2, 3, 1, 4, 0].map(|index| (index, &library.instances[index]));
        let mut picked = Some(3);
        let mut selection = Selection::default();

        for page in [0..2, 2..4, 4..5, 3..5, 0..3] {
            let target = for_results(&rows, library.home, &library);
            picked = retained_pick(picked, target, library.home);
            assert_eq!(target, Some((2, 3)));
            assert_eq!(picked, Some(3));

            let ids: Vec<_> = rows[page].iter().map(|(_, item)| item.id).collect();
            selection.sync(&ids, picked, Instant::now(), true);
            for id in ids {
                assert_eq!(selection.pose(id), Pose::rest(id == 3));
            }
        }
    }

    #[test]
    fn filtered_fallback_does_not_select_a_game_or_change_home() {
        let library = library();
        let rows = [3, 1, 4, 0, 2].map(|index| (index, &library.instances[index]));
        let target = for_results(&rows[..4], library.home, &library);
        assert_eq!(target, Some((4, 5)));
        assert_eq!(for_results(&rows, None, &library), target);
        assert_eq!(retained_pick(None, target, None), None);
        assert_eq!(retained_pick(Some(3), target, library.home), None);
        assert_eq!(retained_pick(None, target, library.home), None);
        assert_eq!(library.home, Some(3));
        assert_eq!(for_results(&rows, library.home, &library), Some((2, 3)));
    }

    #[test]
    fn removed_pick_cannot_transfer_to_the_item_at_its_old_index() {
        let mut library = library();
        library.instances.remove(2);
        let rows: Vec<_> = library.instances.iter().enumerate().collect();
        let target = for_results(&rows, library.home, &library);
        assert_eq!(target, Some((0, 1)));
        assert_eq!(retained_pick(Some(3), target, library.home), None);
    }

    #[test]
    fn a_single_result_or_saved_home_never_invents_a_pick() {
        let library = library();
        let saved = for_results(&[(2, &library.instances[2])], library.home, &library);
        let fallback = for_results(&[(0, &library.instances[0])], library.home, &library);
        assert_eq!(retained_pick(None, saved, library.home), None);
        assert_eq!(retained_pick(None, fallback, library.home), None);
        assert_eq!(retained_pick(Some(3), saved, library.home), Some(3));
        assert_eq!(retained_pick(Some(3), fallback, library.home), None);
        assert_eq!(retained_pick(Some(1), fallback, Some(1)), Some(1));
        assert_eq!(retained_pick(Some(1), fallback, library.home), None);
    }

    #[test]
    fn empty_results_and_unavailable_games_have_no_action_target() {
        let library = library();
        let rows = [1, 3].map(|index| (index, &library.instances[index]));

        assert_eq!(for_results(&[], library.home, &library), None);
        assert_eq!(for_results(&rows, library.home, &library), None);
    }
}
