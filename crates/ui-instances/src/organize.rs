use super::*;
use bamboo_design::design_system::IconName;
use bamboo_ui_store::store;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs::File, io::ErrorKind, path::Path};

const FILE: &str = "organization.json";
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tags {
    pub pinned: bool,
    pub favorite: bool,
    pub group: String,
}

impl Tags {
    pub fn read(dir: &Path) -> anyhow::Result<Self> {
        match File::open(dir.join(FILE)) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn write(&self, dir: &Path, expected: &Self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.group.chars().count() <= 32 && !self.group.chars().any(char::is_control),
            tr!("分组名最多 32 个字符，请勿使用控制字符。")
        );
        let _lock = store::lock(&dir.join("organization.lock"))?;
        anyhow::ensure!(
            &Self::read(dir)? == expected,
            tr!("实例分组已在其他窗口修改，请重新打开。")
        );
        store::write(&dir.join(FILE), self)
    }
}

#[derive(Default)]
pub struct Entry {
    pub tags: Tags,
    pub played: Option<i64>,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Favorites,
    Recent,
    Ungrouped,
    Group(String),
}

impl Filter {
    pub fn matches(&self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Favorites => entry.tags.favorite,
            Self::Recent => entry.played.is_some(),
            Self::Ungrouped => entry.tags.group.is_empty(),
            Self::Group(name) => entry.tags.group == *name,
        }
    }

    pub fn sort_key(&self, entry: &Entry) -> (bool, std::cmp::Reverse<Option<i64>>) {
        if *self == Self::Recent {
            (false, std::cmp::Reverse(entry.played))
        } else {
            (!entry.tags.pinned, std::cmp::Reverse(None))
        }
    }
}

pub fn choices(entries: &HashMap<ItemId, Entry>) -> Vec<Choice<Filter>> {
    let groups = entries
        .values()
        .map(|e| e.tags.group.as_str())
        .filter(|g| !g.is_empty())
        .collect::<BTreeSet<_>>();
    let mut items = vec![
        Choice::localized(Filter::All, "全部分组"),
        Choice::localized(Filter::Ungrouped, "未分组"),
    ];
    items.extend(
        groups
            .into_iter()
            .map(|g| Choice::new(Filter::Group(g.to_owned()), tr_format!("分组 - {}", g))),
    );
    items
}

pub struct Organizer {
    pub entries: HashMap<ItemId, Entry>,
    pub filter: Entity<SelectFieldState<Filter>>,
    pub groups: std::rc::Rc<[Choice<Filter>]>,
    pub group: Entity<InputState>,
    pub draft: Tags,
    pub saving: Option<ItemId>,
}

pub fn load(instance: &Instance) -> Entry {
    let Some(dir) = instance.directory.as_deref() else {
        return Entry::default();
    };

    Entry {
        tags: Tags::read(dir).unwrap_or_default(),
        played: bamboo_ui_launch::history::last_played(dir),
    }
}

impl Organizer {
    pub fn refresh(&mut self, instances: &[Instance], window: &mut Window, cx: &mut App) {
        let mut old = std::mem::take(&mut self.entries);
        for i in instances {
            let mut entry = old.remove(&i.id).unwrap_or_else(|| load(i));
            if i.directory.is_none() {
                entry = Entry::default();
            }

            self.entries.insert(i.id, entry);
        }

        self.refresh_choices(window, cx);
    }

    pub fn refresh_choices(&mut self, window: &mut Window, cx: &mut App) {
        let items = choices(&self.entries);
        self.groups = items.clone().into();

        let value = self
            .filter
            .read(cx)
            .selected_value()
            .filter(|v| items.iter().any(|i| &i.value == *v))
            .cloned()
            .unwrap_or_default();
        self.filter.update(cx, |state, cx| {
            state.set_items(items, window, cx);
            state.set_selected_value(&value, window, cx)
        });
    }

    pub fn begin(&mut self, id: ItemId, window: &mut Window, cx: &mut App) {
        self.draft = self
            .entries
            .get(&id)
            .map(|e| e.tags.clone())
            .unwrap_or_default();
        self.group.update(cx, |input, cx| {
            input.set_value(self.draft.group.clone(), window, cx)
        });
    }

    pub fn matches(&self, id: ItemId, filter: Option<&Filter>) -> bool {
        match filter {
            None | Some(Filter::All) => true,
            Some(filter) => self
                .entries
                .get(&id)
                .is_some_and(|entry| filter.matches(entry)),
        }
    }

    pub fn sort(&self, visible: &mut [(usize, &Instance)], order: Order) {
        sort_visible(visible, &self.entries, order);
    }

    pub fn labels(&self, id: ItemId) -> impl Iterator<Item = &str> {
        self.markers(id).map(|(label, _)| label)
    }

    pub fn markers(&self, id: ItemId) -> impl Iterator<Item = (&str, IconName)> {
        let tags = self.entries.get(&id).map(|e| &e.tags);

        [
            tags.filter(|t| t.pinned)
                .map(|_| (tr!("置顶"), IconName::Pin)),
            tags.filter(|t| t.favorite)
                .map(|_| (tr!("收藏"), IconName::Star)),
            tags.map(|t| t.group.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| (s, IconName::Folder)),
        ]
        .into_iter()
        .flatten()
    }
}

fn sort_visible(
    visible: &mut [(usize, &Instance)],
    entries: &HashMap<ItemId, Entry>,
    order: Order,
) {
    use std::cmp::Reverse;

    let filter = if order == Order::Recent {
        Filter::Recent
    } else {
        Filter::All
    };
    let primary = |item: &Instance| {
        entries
            .get(&item.id)
            .map_or((true, Reverse(None)), |entry| filter.sort_key(entry))
    };

    // Keep pinned items first without re-sorting the whole list after the secondary key.
    match order {
        Order::Default | Order::Recent => visible.sort_by_cached_key(|(_, item)| primary(item)),
        Order::Name => {
            visible.sort_by_cached_key(|(_, item)| (primary(item), item.name.to_lowercase()))
        }
        Order::Version => visible
            .sort_by_cached_key(|(_, item)| (primary(item), Reverse(version_key(&item.version)))),
    }
}

fn version_key(version: &str) -> (Option<Vec<u64>>, String) {
    let parts = version.split('.').map(|s| s.parse::<u64>().ok()).collect();

    (parts, version.to_owned())
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/organize.rs"]
mod tests;
