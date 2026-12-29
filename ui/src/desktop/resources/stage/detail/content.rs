use super::*;
use crate::design_system::TextView;
use crate::minecraft::modrinth;
use bamboo_ui_assets::project_media;
use gpui_kit::{FocusHandle, ScrollHandle, Task};

pub(in crate::desktop::resources) struct ProjectDialog {
    pub(super) project: Project,
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    pub(super) choices: std::cell::OnceCell<std::rc::Rc<[Choice<String>]>>,
    body: Remote<SharedString>,
    summary: String,
    task: Option<Task<()>>,
}

impl ResourcesView {
    pub(in crate::desktop::resources) fn dismiss_detail(&mut self) -> bool {
        if self.detail.take().is_none() {
            return false;
        }
        let browser = &mut self.resources;
        browser.remote.versions_task = None;
        browser.remote.project = None;
        browser.remote.versions = Remote::Idle;
        browser.curseforge.clear_versions();
        browser.release = None;
        true
    }

    pub(super) fn close_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dismiss_detail() {
            self.page_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(in crate::desktop::resources) fn open_detail(
        &mut self,
        project: Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let summary = match project {
            Project::Modrinth(_) => self.resources.remote.project().map(|p| &p.description),
            Project::CurseForge(_) => self.resources.curseforge.project().map(|p| &p.summary),
        };
        let Some(summary) = summary else { return };
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.detail = Some(ProjectDialog {
            project,
            focus,
            summary: summary.clone(),
            body: Remote::Idle,
            scroll: ScrollHandle::new(),
            choices: Default::default(),
            task: None,
        });
        self.load_description(cx);
    }

    fn load_description(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.detail.as_mut() else {
            return;
        };
        if matches!(dialog.body, Remote::Loading) {
            return;
        }

        let project = dialog.project.clone();
        let client = self
            .resources
            .curseforge
            .client
            .as_ref()
            .ok()
            .cloned()
            .flatten();
        dialog.body = Remote::Loading;
        dialog.task = Some(cx.spawn(async move |view, cx| {
            let key = project.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match key {
                        Project::Modrinth(id) => {
                            modrinth::project_description(&id).map_err(|err| err.to_string())
                        }
                        Project::CurseForge(id) => client
                            .ok_or_else(|| "CurseForge".to_owned())
                            .and_then(|client| {
                                client.description(id).map_err(|err| err.to_string())
                            }),
                    }
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(d) = view.detail.as_mut().filter(|d| d.project == project) else {
                    return;
                };
                d.body = match result {
                    Ok(body) => Remote::Ready(body.into()),
                    Err(error) => Remote::Failed(error),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn open_link(link: &SharedString, cx: &mut App) {
    if let Ok(url) = url::Url::parse(link)
        && url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
    {
        cx.open_url(url.as_str());
    }
}

impl ProjectDialog {
    pub(super) fn article_pending(&self) -> bool {
        self.body.pending()
    }

    pub(super) fn article(&self, cx: &Context<ResourcesView>) -> Div {
        let id = "project-description";
        let body = column().w_full().flex_none().gap(ui_length(SPACE_S3));
        match &self.body {
            Remote::Ready(value) if !value.trim().is_empty() => {
                let article = match self.project {
                    Project::Modrinth(_) => TextView::markdown(id, value.clone()),
                    Project::CurseForge(_) => TextView::html(id, value.clone()),
                };
                body.child(
                    article
                        .w_full()
                        .scrollable(false)
                        .selectable(true)
                        .image_source(|uri| project_media(uri.to_string().into()))
                        .on_link_click(|url, _, _, cx| open_link(url, cx)),
                )
            }
            Remote::Failed(_) => body.child(self.summary.clone()).child(
                row().child(muted(tr!("无法加载项目内容"), cx)).child(
                    Button::new("retry-article", tr!("重试"))
                        .on_click(cx.listener(|view, _, _, cx| view.load_description(cx))),
                ),
            ),
            Remote::Loading | Remote::Idle => body,
            _ if self.summary.is_empty() => body.child(muted(tr!("暂无简介"), cx)),
            _ => body.child(self.summary.clone()),
        }
    }
}
