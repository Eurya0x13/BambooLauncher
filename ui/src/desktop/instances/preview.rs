use super::{AppShell, Instance, ItemId};
use crate::desktop::{home, model::Library};
use bamboo_ui_home::terrain::World;

/// The home selection already passed the playability check. If it is outside this page,
/// preview the first playable result in display order without changing the saved selection.
pub(super) fn on_page(
    page: &[(usize, &Instance)],
    current: Option<ItemId>,
    library: &Library,
) -> Option<(usize, ItemId)> {
    page.iter()
        .find(|(_, item)| Some(item.id) == current)
        .or_else(|| {
            page.iter()
                .find(|(_, item)| home::is_playable(library, item))
        })
        .map(|(index, item)| (*index, item.id))
}

/// The current page can suggest a launch target, but cannot select an island on its own.
pub(super) fn visible_pick(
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
    fn preview_follows_the_page_and_restores_home_when_it_returns() {
        let library = library();
        let rows = [3, 1, 4, 0, 2].map(|index| (index, &library.instances[index]));
        let preview = |page: &[_]| on_page(page, library.home, &library);

        assert_eq!(preview(&rows), Some((2, 3)));
        assert_eq!(preview(&rows[..3]), Some((4, 5)));
        assert_eq!(preview(&rows[3..]), Some((2, 3)));
        assert_eq!(preview(&rows[3..4]), Some((0, 1)));
        assert_eq!(preview(&rows), Some((2, 3)));
        assert_eq!(library.home, Some(3));
    }

    #[test]
    fn a_single_result_or_saved_home_never_invents_a_pick() {
        let library = library();
        let saved = on_page(&[(2, &library.instances[2])], library.home, &library);
        let fallback = on_page(&[(0, &library.instances[0])], library.home, &library);
        assert_eq!(visible_pick(None, saved, library.home), None);
        assert_eq!(visible_pick(None, fallback, library.home), None);
        assert_eq!(visible_pick(Some(3), saved, library.home), Some(3));
        assert_eq!(visible_pick(Some(3), fallback, library.home), None);
        assert_eq!(visible_pick(Some(1), fallback, Some(1)), Some(1));
        assert_eq!(visible_pick(Some(1), fallback, library.home), None);
    }

    #[test]
    fn empty_results_and_unavailable_games_have_no_action_target() {
        let library = library();
        let rows = [1, 3].map(|index| (index, &library.instances[index]));

        assert_eq!(on_page(&[], library.home, &library), None);
        assert_eq!(on_page(&rows, library.home, &library), None);
    }
}
