use super::*;
use crate::design_system::{labeled_checkbox, text_field_on};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs::File, io::ErrorKind, path::Path};

const FILE: &str = "organization.json";
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Tags {
    pinned: bool,
    favorite: bool,
    group: String,
}

impl Tags {
    fn read(dir: &Path) -> anyhow::Result<Self> {
        match File::open(dir.join(FILE)) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }
    fn write(&self, dir: &Path, expected: &Self) -> anyhow::Result<()> {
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
struct Entry {
    tags: Tags,
    played: Option<i64>,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub(super) enum Filter {
    #[default]
    All,
    Favorites,
    Recent,
    Ungrouped,
    Group(String),
}

impl Filter {
    fn matches(&self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Favorites => entry.tags.favorite,
            Self::Recent => entry.played.is_some(),
            Self::Ungrouped => entry.tags.group.is_empty(),
            Self::Group(name) => entry.tags.group == *name,
        }
    }
    fn sort_key(&self, entry: &Entry) -> (bool, std::cmp::Reverse<Option<i64>>) {
        if *self == Self::Recent {
            (false, std::cmp::Reverse(entry.played))
        } else {
            (!entry.tags.pinned, std::cmp::Reverse(None))
        }
    }
}

fn choices(entries: &HashMap<ItemId, Entry>) -> Vec<Choice<Filter>> {
    let groups = entries
        .values()
        .map(|e| e.tags.group.as_str())
        .filter(|g| !g.is_empty())
        .collect::<BTreeSet<_>>();
    let mut items = vec![
        Choice::localized(Filter::All, "全部实例"),
        Choice::localized(Filter::Favorites, "我的收藏"),
        Choice::localized(Filter::Recent, "最近游玩"),
        Choice::localized(Filter::Ungrouped, "未分组"),
    ];
    items.extend(
        groups
            .into_iter()
            .map(|g| Choice::new(Filter::Group(g.to_owned()), tr_format!("分组 - {}", g))),
    );
    items
}

pub(super) struct Organizer {
    entries: HashMap<ItemId, Entry>,
    pub(super) filter: Entity<SelectFieldState<Filter>>,
    group: Entity<InputState>,
    draft: Tags,
    saving: Option<ItemId>,
}

fn load(instance: &Instance) -> Entry {
    let Some(dir) = instance.directory.as_deref() else {
        return Entry::default();
    };
    Entry {
        tags: Tags::read(dir).unwrap_or_default(),
        played: crate::desktop::launch::history::last_played(dir),
    }
}

impl Organizer {
    pub(super) fn new(
        instances: &[Instance],
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let entries = instances.iter().map(|i| (i.id, load(i))).collect();
        let filter = select(choices(&entries), Filter::All, window, cx, |view, _, cx| {
            view.instance_filter_changed(cx)
        });
        let group = input("留空取消分组", window, cx, |_, _| {});
        Self {
            entries,
            filter,
            group,
            draft: Default::default(),
            saving: None,
        }
    }

    pub(super) fn refresh(&mut self, instances: &[Instance], window: &mut Window, cx: &mut App) {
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
    fn refresh_choices(&self, window: &mut Window, cx: &mut App) {
        let items = choices(&self.entries);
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
    pub(super) fn begin(&mut self, id: ItemId, window: &mut Window, cx: &mut App) {
        self.draft = self
            .entries
            .get(&id)
            .map(|e| e.tags.clone())
            .unwrap_or_default();
        self.group.update(cx, |input, cx| {
            input.set_value(self.draft.group.clone(), window, cx)
        });
    }
    pub(super) fn matches(&self, id: ItemId, filter: Option<&Filter>) -> bool {
        filter.is_none_or(|f| {
            self.entries
                .get(&id)
                .map_or(*f == Filter::All, |e| f.matches(e))
        })
    }
    pub(super) fn sort(&self, visible: &mut [(usize, &Instance)], cx: &App) {
        let f = self
            .filter
            .read(cx)
            .selected_value()
            .unwrap_or(&Filter::All);
        visible.sort_by_cached_key(|(_, i)| {
            self.entries
                .get(&i.id)
                .map_or((true, std::cmp::Reverse(None)), |e| f.sort_key(e))
        });
    }
    pub(super) fn labels(&self, id: ItemId) -> impl Iterator<Item = &str> {
        self.markers(id).map(|(label, _)| label)
    }

    pub(super) fn markers(&self, id: ItemId) -> impl Iterator<Item = (&str, IconName)> {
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

impl AppShell {
    pub(in crate::desktop) fn mark_played(&mut self, id: ItemId) {
        self.instance_list
            .organizer
            .entries
            .entry(id)
            .or_default()
            .played = Some(chrono::Utc::now().timestamp_millis());
    }

    fn save_organization(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self.library.instance(id).and_then(|i| i.directory.clone()) else {
            return;
        };
        let organizer = &mut self.instance_list.organizer;
        if organizer.saving.is_some() || self.detail.instance != Some(id) {
            return;
        }
        let mut tags = organizer.draft.clone();
        tags.group = organizer.group.read(cx).value().trim().to_string();
        let expected = organizer.entries.entry(id).or_default().tags.clone();
        organizer.saving = Some(id);
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { tags.write(&dir, &expected).map(|_| tags) });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let org = &mut view.instance_list.organizer;
                org.saving = None;
                if view.library.instance(id).is_none() {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(tags) => {
                        org.entries.entry(id).or_default().tags = tags;
                        org.refresh_choices(window, cx);
                        if view.detail.instance == Some(id) {
                            org.begin(id, window, cx);
                        }
                        view.instance_filter_changed(cx);
                        view.notify_success(tr!("实例整理已保存"), cx);
                    }
                    Err(e) => view.notify_error(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn organization_panel(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let org = &self.instance_list.organizer;
        let pending = org.saving.is_some();
        let mut draft = org.draft.clone();
        draft.group = org.group.read(cx).value().trim().to_owned();
        let unchanged = org.entries.get(&id).is_none_or(|e| e.tags == draft);
        self.workspace_panel(cx)
            .gap(SPACE_S2)
            .child(
                row()
                    .justify_between()
                    .child(TEXT_H3.apply(div().child(tr!("实例整理"))))
                    .child(
                        Button::new("save-organization", tr!("保存"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(pending || unchanged))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.save_organization(id, window, cx)
                            })),
                    ),
            )
            .child(
                row()
                    .gap(SPACE_S3)
                    .flex_wrap()
                    .child(labeled_checkbox(
                        "favorite-instance",
                        tr!("收藏"),
                        draft.favorite,
                        pending,
                        cx.listener(|view, val, _, cx| {
                            view.instance_list.organizer.draft.favorite = *val;
                            cx.notify();
                        }),
                    ))
                    .child(labeled_checkbox(
                        "pin-instance",
                        tr!("置顶"),
                        draft.pinned,
                        pending,
                        cx.listener(|view, val, _, cx| {
                            view.instance_list.organizer.draft.pinned = *val;
                            cx.notify();
                        }),
                    )),
            )
            .child(text_field_on(
                "instance-group",
                tr!("自定义分组"),
                &org.group,
                None,
                self.appearance.workspace_surface(cx),
                cx,
            ))
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/organize.rs"]
mod tests;
