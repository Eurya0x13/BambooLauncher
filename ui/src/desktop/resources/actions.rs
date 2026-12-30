use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{ClipboardItem, MouseButton, WeakEntity};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Project {
    Modrinth(String),
    CurseForge(u32),
}

impl Project {
    pub(super) fn url(&self, kind: ResourceKind) -> Option<String> {
        match self {
            Self::CurseForge(id) if *id != 0 => {
                Some(format!("https://www.curseforge.com/projects/{id}"))
            }
            Self::Modrinth(id)
                if !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric()) =>
            {
                let section = match kind {
                    ResourceKind::Pack => "modpack",
                    ResourceKind::Mod => "mod",
                    ResourceKind::Texture => "resourcepack",
                    ResourceKind::Shader => "shader",
                    ResourceKind::Data => "datapack",
                    ResourceKind::World => return None,
                };
                Some(format!("https://modrinth.com/{section}/{id}"))
            }
            _ => None,
        }
    }

    pub(super) fn select(
        &self,
        view: &mut ResourcesView,
        window: &mut Window,
        cx: &mut Context<ResourcesView>,
    ) {
        if !view.active || view.detail.is_some() {
            return;
        }
        match self {
            Self::Modrinth(id) => view.select_modrinth_project(id.clone(), window, cx),
            Self::CurseForge(id) => view.select_curseforge_project(*id, window, cx),
        }
        view.open_detail(self.clone(), window, cx);
    }

    pub(super) fn wrap(
        self,
        owner: WeakEntity<ResourcesView>,
        item: &ResourceRow<'_>,
        row: impl IntoElement + 'static,
    ) -> AnyElement {
        let name = item.title.to_owned();
        let click_owner = owner.clone();
        let project = self.clone();
        let trigger = Button::with_content(format!("open-resource-{}", item.id), name.clone(), row)
            .tile()
            .full_width()
            .variant(ButtonVariant::Ghost)
            .padding(SPACE_S0, SPACE_S0)
            .on_click(move |_, window, cx| {
                let _ = click_owner.update(cx, |view, cx| project.select(view, window, cx));
            });
        menu::attach(
            format!("resource-menu-{}-{}", item.source, item.id),
            trigger,
            MouseButton::Right,
            name.clone(),
            move |popup, cx| {
                let Some(shell) = owner.upgrade() else {
                    return vec![];
                };
                let view = shell.read(cx);
                let kind = view.resources.kind;
                let mut entries = Vec::new();
                let (label, icon) = (tr!("查看详情"), IconName::Info);
                let url = self.url(kind);
                let select_owner = owner.clone();
                entries.push(menu::entry(
                    1,
                    label,
                    icon,
                    false,
                    popup.clone(),
                    cx,
                    move |window, cx| {
                        let _ = select_owner.update(cx, |view, cx| self.select(view, window, cx));
                    },
                ));
                if let Some(link) = url.clone() {
                    entries.push(menu::entry(
                        2,
                        tr!("打开项目页"),
                        IconName::Globe,
                        false,
                        popup.clone(),
                        cx,
                        move |_, cx| cx.open_url(&link),
                    ));
                }
                for (id, label, value) in
                    [(3, tr!("复制名称"), Some(name)), (4, tr!("复制链接"), url)]
                {
                    let Some(value) = value else { continue };
                    let owner = owner.clone();
                    entries.push(menu::entry(
                        id,
                        label,
                        IconName::Copy,
                        false,
                        popup.clone(),
                        cx,
                        move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                            let _ =
                                owner.update(cx, |view, cx| view.notify_success(tr!("已复制"), cx));
                        },
                    ));
                }
                entries
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_links_are_scoped_to_the_source_and_category() {
        use ResourceKind::*;
        for (kind, section) in [
            (Pack, "modpack"),
            (Mod, "mod"),
            (Texture, "resourcepack"),
            (Shader, "shader"),
            (Data, "datapack"),
        ] {
            assert_eq!(
                Project::Modrinth("Ab12".into()).url(kind),
                Some(format!("https://modrinth.com/{section}/Ab12"))
            );
        }
        assert_eq!(
            Project::CurseForge(42).url(World).as_deref(),
            Some("https://www.curseforge.com/projects/42")
        );
        assert_eq!(Project::Modrinth("Ab12".into()).url(World), None);
        assert_eq!(Project::CurseForge(0).url(Mod), None);
        for id in ["", "../mod", "x?redirect=1"] {
            assert_eq!(Project::Modrinth(id.into()).url(Mod), None);
        }
    }
}
