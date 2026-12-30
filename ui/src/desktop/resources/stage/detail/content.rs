use super::*;
use crate::design_system::TextView;
use crate::minecraft::modrinth;
use bamboo_ui_assets::ProjectImages;
use gpui_kit::{FocusHandle, ScrollHandle, Task};

pub(in crate::desktop::resources) struct ProjectDialog {
    pub(super) project: Project,
    pub(super) focus: FocusHandle,
    pub(super) closing: bool,
    pub(super) scroll: ScrollHandle,
    pub(super) images: ProjectImages,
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

    pub(in crate::desktop::resources) fn close_detail(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.reduce_motion() || window.is_a11y_active() {
            return self.finish_detail(window, cx);
        }
        let Some(dialog) = self.detail.as_mut() else {
            return;
        };
        if dialog.closing {
            return;
        }
        dialog.closing = true;
        // Retain the last visible body, never an in-flight fetch.
        dialog.task = None;
        self.resources.remote.versions_task = None;
        self.resources.curseforge.versions_task = None;
        dialog.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn finish_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            closing: false,
            summary: summary.clone(),
            body: Remote::Idle,
            scroll: ScrollHandle::new(),
            images: ProjectImages::default(),
            choices: Default::default(),
            task: None,
        });
        self.load_description(cx);
    }

    pub(super) fn load_description(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.detail.as_mut() else {
            return;
        };
        if dialog.closing || matches!(dialog.body, Remote::Loading) {
            return;
        }

        let project = dialog.project.clone();
        let focus = dialog.focus.clone();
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
                let Some(d) = view
                    .detail
                    .as_mut()
                    .filter(|d| !d.closing && d.focus == focus && d.project == project)
                else {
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

// Only remove a plain opening heading. In particular, preserve Markdown code indentation
// and any HTML heading with attributes, links or embedded artwork.
fn article_text<'a>(project: &Project, title: &str, source: &'a str) -> &'a str {
    let title = title.trim();
    if title.is_empty() {
        return source;
    }

    match project {
        Project::Modrinth(_) => {
            let mut start = source;
            while let Some((line, rest)) = start.split_once('\n') {
                if !line.trim().is_empty() {
                    break;
                }
                start = rest;
            }
            let (line, rest) = start.split_once('\n').unwrap_or((start, ""));
            let marker = line.trim_start_matches(' ');
            if line.len() - marker.len() < 4
                && let Some(heading) = marker
                    .strip_prefix("## ")
                    .or_else(|| marker.strip_prefix("# "))
                && heading.trim() == title
                && !heading.contains(['[', '<', '*', '`'])
            {
                return rest;
            }
        }
        Project::CurseForge(_) => {
            let start = source.trim_start();
            for (open, close) in [("<h1>", "</h1>"), ("<h2>", "</h2>")] {
                if let Some(content) = start.strip_prefix(open)
                    && let Some((heading, rest)) = content.split_once(close)
                    && !heading.contains('<')
                    && heading.trim() == title
                {
                    return rest;
                }
            }
        }
    }
    source
}

// A short HTML description often contains only the same summary as the search result.
fn use_summary(project: &Project, text: &str, summary: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return true;
    }
    if !matches!(project, Project::CurseForge(_)) {
        return false;
    }
    let plain = text
        .strip_prefix("<p>")
        .and_then(|s| s.strip_suffix("</p>"))
        .unwrap_or(text)
        .trim();
    matches!(plain, "" | "<br>" | "<br/>" | "<br />")
        || (plain == summary && !plain.contains(['<', '&']))
}

impl ProjectDialog {
    pub(super) fn article_pending(&self) -> bool {
        self.body.pending()
    }

    pub(super) fn article_failed(&self) -> bool {
        matches!(self.body, Remote::Failed(_))
    }

    pub(super) fn article(
        &self,
        title: &str,
        versions_failed: bool,
        cx: &Context<ResourcesView>,
    ) -> Div {
        let id = "project-description";
        let body = column().w_full().flex_none().gap(ui_length(SPACE_S3));
        let summary = self.summary.trim();
        let fallback = || {
            if summary.is_empty() {
                muted(tr!("暂无简介"), cx)
            } else {
                TEXT_BODY.apply(div().child(summary.to_owned()))
            }
        };
        match &self.body {
            Remote::Ready(value) => {
                let text = article_text(&self.project, title, value);
                if use_summary(&self.project, text, summary) {
                    return body.child(fallback());
                }
                let content = if text.len() == value.len() {
                    value.clone()
                } else {
                    text.to_owned().into()
                };
                let images = self.images.clone();
                let article = match self.project {
                    Project::Modrinth(_) => TextView::markdown(id, content),
                    Project::CurseForge(_) => TextView::html(id, content),
                };
                body.child(
                    article
                        .w_full()
                        .scrollable(false)
                        .selectable(true)
                        .image_source(move |uri| images.source(uri.to_string().into()))
                        .on_link_click(|url, _, _, cx| open_link(url, cx)),
                )
            }
            // When both requests failed the footer retries them together.
            Remote::Failed(_) if versions_failed => body.child(fallback()),
            Remote::Failed(_) => body.children((!summary.is_empty()).then(fallback)).child(
                row().child(muted(tr!("无法加载项目内容"), cx)).child(
                    Button::new("retry-article", tr!("重试"))
                        .on_click(cx.listener(|view, _, _, cx| view.load_description(cx))),
                ),
            ),
            Remote::Loading | Remote::Idle => body,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_matching_heading_is_removed() {
        let md = Project::Modrinth(String::new());
        let html = Project::CurseForge(1);
        assert_eq!(article_text(&md, "竹林", "\n## 竹林\r\n# 竹林"), "# 竹林");
        assert_eq!(article_text(&md, "竹林", "# 竹林"), "");
        assert_eq!(article_text(&html, "竹林", "<h1>竹林</h1>"), "");
        let text = " <h2>竹林</h2><p>简介</p>";
        assert_eq!(article_text(&html, "竹林", text), "<p>简介</p>");
    }

    #[test]
    fn only_empty_or_repeated_plain_descriptions_use_the_summary() {
        let project = Project::CurseForge(1);
        assert!(use_summary(&project, "<p>简介</p>", "简介"));
        assert!(use_summary(&project, "<p><br /></p>", "简介"));
        assert!(use_summary(&Project::Modrinth(String::new()), "  ", "简介"));
        assert!(!use_summary(&project, "<p>正文</p>", "简介"));
        assert!(!use_summary(&project, "<p><img src='x'></p>", "简介"));
    }

    #[test]
    fn keep_other_headings_and_non_text_content() {
        let md = Project::Modrinth(String::new());
        for text in [
            "# Bamboo",
            "### 竹林",
            "    # 竹林",
            "# ![竹林](logo)",
            "正文\n# 竹林",
        ] {
            assert_eq!(article_text(&md, "竹林", text), text);
        }
        for text in [
            "<h2>竹林 2</h2>",
            "<h2><b>竹林</b></h2>",
            "<img><h1>竹林</h1>",
        ] {
            assert_eq!(article_text(&Project::CurseForge(1), "竹林", text), text);
        }
    }
}
