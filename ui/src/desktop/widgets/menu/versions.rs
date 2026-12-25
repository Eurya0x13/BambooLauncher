//! The filter belongs to the open popover, never to the resource query or selected game.
use super::*;
use crate::design_system::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Entity};

type Confirm = Box<dyn Fn(&mut Window, &mut App)>;

struct Search {
    input: Entity<InputState>,
    confirm: Option<Confirm>,
}

impl Search {
    fn new(window: &mut Window, cx: &mut gpui_kit::Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("搜索版本号")));
        cx.subscribe_in(&input, window, |search, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter {
                secondary: false,
                shift: false,
            } => {
                if let Some(confirm) = &search.confirm {
                    confirm(window, cx);
                }
            }
            _ => {}
        })
        .detach();

        Self {
            input,
            confirm: None,
        }
    }
}

/// Keep the index into the original choices so identical labels do not select another value.
pub(super) struct Versions {
    pub(super) input: Entity<InputState>,
    pub(super) matching: Option<Vec<usize>>,
}

impl Versions {
    pub(super) fn new<T: Clone + 'static>(
        items: &[Choice<T>],
        version: fn(&T) -> Option<&str>,
        popup: WeakEntity<PopoverState>,
        select: Rc<impl Fn(&T, &mut Window, &mut App) + 'static>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let key = ("menu-versions", popup.entity_id());
        let search = window.use_keyed_state(key, cx, Search::new);
        let input = search.read(cx).input.clone();
        let query = input.read(cx).value();
        let matching = matches(items, version, query.as_ref());
        let first = matching.as_ref().and_then(|ids| ids.first()).copied();

        search.update(cx, |search, _| {
            search.confirm = first.map(|index| {
                let value = items[index].value.clone();
                Box::new(move |window: &mut Window, cx: &mut App| {
                    let _ = popup.update(cx, |state, cx| state.dismiss(window, cx));
                    select(&value, window, cx);
                }) as Confirm
            });
        });

        Self { input, matching }
    }
}

fn matches<T>(
    items: &[Choice<T>],
    version: fn(&T) -> Option<&str>,
    query: &str,
) -> Option<Vec<usize>> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return None;
    }

    // Keep source ordering within each group. An exact release outranks its pre-releases.
    let mut exact = Vec::new();
    let mut partial = Vec::new();
    for (i, choice) in items.iter().enumerate() {
        let Some(name) = version(&choice.value) else {
            continue;
        };
        if name.eq_ignore_ascii_case(&query) {
            exact.push(i);
        } else if name.to_ascii_lowercase().contains(&query) {
            partial.push(i);
        }
    }

    exact.extend(partial);
    Some(exact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_match_source_ids_and_prioritize_exact_releases() {
        let items = [
            Choice::new(None, "All versions"),
            Choice::new(None, "Follow 26.4"),
            Choice::new(Some("26.4-rc-2"), "Release candidate"),
            Choice::new(Some("26.4-rc-1"), "Release candidate"),
            Choice::new(Some("26.4"), "Release"),
            Choice::new(Some("1.20.1"), "Release"),
        ];
        let search = |q| matches(&items, |v| *v, q);
        assert_eq!(search("  "), None);
        assert_eq!(search(" 26.4  "), Some(vec![4, 2, 3]));
        assert_eq!(search("RC"), Some(vec![2, 3]));
        assert_eq!(search("1.20"), Some(vec![5]));
        assert_eq!(search("missing"), Some(Vec::new()));
    }
}
