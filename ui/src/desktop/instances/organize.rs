use super::*;
use crate::design_system::text_field_on;
pub(super) use bamboo_ui_instances::organize::*;

pub(super) fn new_organizer(
    instances: &[Instance],
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> Organizer {
    let entries = instances.iter().map(|i| (i.id, load(i))).collect();
    let (groups, group_counts) = choices(&entries);
    let filter = select(groups.clone(), Filter::All, window, cx, |view, _, cx| {
        view.instance_filter_changed(cx)
    });
    let group = input("留空取消分组", window, cx, |_, _| {});

    Organizer {
        entries,
        groups: groups.into(),
        group_counts,
        filter,
        group,
        draft: Default::default(),
        saving: None,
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
        if self.detail.instance != Some(id) {
            return;
        }

        let organizer = &self.instance_list.organizer;
        let mut tags = organizer.draft.clone();
        tags.group = organizer.group.read(cx).value().trim().to_string();
        self.write_instance_tags(id, tags, window, cx);
    }

    pub(super) fn write_instance_tags(
        &mut self,
        id: ItemId,
        tags: Tags,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.library.instance(id).and_then(|i| i.directory.clone()) else {
            return;
        };

        let organizer = &mut self.instance_list.organizer;
        if organizer.saving.is_some() {
            return;
        }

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

        column()
            .gap(SPACE_S2)
            .child(
                row()
                    .gap(SPACE_S3)
                    .flex_wrap()
                    .child(tool_option(
                        "favorite-instance",
                        tr!("收藏"),
                        draft.favorite,
                        pending,
                        cx.listener(|view, val, _, cx| {
                            view.instance_list.organizer.draft.favorite = *val;
                            cx.notify();
                        }),
                    ))
                    .child(tool_option(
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
                if self.appearance.compact {
                    palette(cx).surface
                } else {
                    palette(cx).canvas
                },
                cx,
            ))
            .child(
                row().justify_end().child(
                    Button::new("save-organization", tr!("保存"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .state(ButtonState::disabled_if(pending || unchanged))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.save_organization(id, window, cx)
                        })),
                ),
            )
    }
}
