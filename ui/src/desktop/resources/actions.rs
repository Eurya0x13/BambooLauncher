use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{ClipboardItem, MouseButton, WeakEntity};

#[derive(Clone)]
pub(super) enum Project {
    Modrinth(String),
    CurseForge(u32),
}

impl Project {
    fn url(&self, kind: ResourceKind) -> Option<String> {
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

    /// Install the best version. Read the versions first when they are unknown.
    pub(super) fn install(
        &self,
        view: &mut AppShell,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) {
        self.select(view, false, window, cx);
        view.resources.quick = true;
        view.finish_quick_install(window, cx);
    }

    fn select(
        &self,
        view: &mut AppShell,
        refresh: bool,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) {
        view.resources.quick = false;

        if view.resources.pane == Pane::Results {
            view.resources.pane = Pane::Detail;
            view.resources.filters_expanded = false;
            view.resources.wheel.set(None);
            view.page_motion = Some(PageMotion::slide_from(SPACE_S3));
            cx.notify();
        }
        match self {
            Self::Modrinth(id) => view.select_modrinth_project(id.clone(), refresh, window, cx),
            Self::CurseForge(id) => view.select_curseforge_project(*id, refresh, window, cx),
        }
    }

    // Only offer installation for the exact version shown in the inspector.
    fn installable(&self, view: &AppShell, cx: &App) -> bool {
        match self {
            Self::Modrinth(id) => view.can_install_modrinth(id, cx),
            Self::CurseForge(id) => view.can_install_curseforge(*id, cx),
        }
    }

    pub(super) fn wrap(
        self,
        owner: WeakEntity<AppShell>,
        item: &ResourceRow<'_>,
        row: impl IntoElement + 'static,
        opacity: f32,
        inset: Option<Pixels>,
    ) -> AnyElement {
        let selected = item.selected;
        let name = item.title.to_owned();
        let click_owner = owner.clone();
        let project = self.clone();
        let trigger = Button::with_content(format!("open-resource-{}", item.id), name.clone(), row)
            .tile()
            .full_width()
            .variant(ButtonVariant::Ghost)
            .surface_opacity(opacity)
            .selected_row(selected)
            .when_some(inset, |button, inset| button.padding(inset, px(0.)))
            .on_click(move |_, window, cx| {
                let _ = click_owner.update(cx, |view, cx| project.select(view, false, window, cx));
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
                if selected && self.installable(view, cx) {
                    let label =
                        if kind == ResourceKind::Data && view.resources.world_id(cx).is_none() {
                            tr!("下载到实例")
                        } else {
                            kind.install_action()
                        };
                    let project = self.clone();
                    let owner = owner.clone();
                    entries.push(menu::entry(
                        0,
                        label,
                        IconName::Download,
                        false,
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                if view.resources.kind == kind && project.installable(view, cx) {
                                    match project {
                                        Project::Modrinth(_) => {
                                            view.install_modrinth_selection(window, cx)
                                        }
                                        Project::CurseForge(_) => {
                                            view.install_curseforge_selection(window, cx)
                                        }
                                    }
                                }
                            });
                        },
                    ));
                }
                let (label, icon) = if selected {
                    (tr!("刷新版本"), IconName::RefreshCw)
                } else {
                    (tr!("查看详情"), IconName::Info)
                };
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
                        let _ = select_owner
                            .update(cx, |view, cx| self.select(view, selected, window, cx));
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
    fn narrow_results_open_only_on_demand_and_keep_detail_on_redraw() {
        use super::super::Pane;
        assert_eq!(Pane::Split.resize(true), Pane::Results);
        assert_eq!(Pane::Results.resize(true), Pane::Results);
        assert_eq!(Pane::Detail.resize(true), Pane::Detail);
        assert_eq!(Pane::Detail.resize(false), Pane::Split);
        assert_eq!(Pane::Results.resize(false), Pane::Split);
    }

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
