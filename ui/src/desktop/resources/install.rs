use std::path::{Path, PathBuf};

use gpui_kit::{App, Context, Div, ParentElement as _, Styled as _, Window};

use crate::{
    design_system::{Button, ButtonState, ButtonVariant, StatusTone, progress, status, tokens::*},
    minecraft::modrinth::{ContentKind, PackDirectory},
};

use crate::desktop::staging::stage_action;

use super::{AppShell, Instance, ItemId, Route, WorldSave, column, row};

pub(super) enum InstallIssue {
    Target,
    Busy,
    Incompatible(String),
    World,
    ModLoader,
    ProjectInstalled,
    Unavailable,
}

impl InstallIssue {
    pub(super) fn message(&self) -> String {
        match self {
            Self::Target => tr!("请先新建实例，再选择安装目标。").into(),
            Self::Busy => tr!("目标实例有安装任务。").into(),
            Self::Incompatible(target) => {
                tr_format!(
                    "所选版本与「{target}」不兼容，请更换版本或目标实例。",
                    target = target
                )
            }
            Self::World => tr!("目标存档不存在，请重新选择。").into(),
            Self::ModLoader => tr!("请选择带 Mod 加载器的实例。").into(),
            Self::ProjectInstalled => tr!("该项目已安装到当前目标。").into(),
            Self::Unavailable => tr!("所选文件暂不可校验或下载。").into(),
        }
    }
}

impl AppShell {
    pub(super) fn resource_install_target(&self, cx: &App) -> Result<&Instance, InstallIssue> {
        let target = self
            .resources
            .target(&self.library, cx)
            .ok_or(InstallIssue::Target)?;

        if target.directory.is_none() || self.instance_busy(target.id) {
            return Err(InstallIssue::Busy);
        }

        Ok(target)
    }

    pub(super) fn resource_install_world<'a>(
        &self,
        kind: ContentKind,
        target: &'a Instance,
        cx: &App,
    ) -> Result<Option<&'a WorldSave>, InstallIssue> {
        if kind != ContentKind::DataPack || self.resources.world_id(cx).is_none() {
            return Ok(None);
        }

        self.resources
            .selected_world(target, cx)
            .map(Some)
            .ok_or(InstallIssue::World)
    }

    pub(super) fn resource_return_route(&self, id: ItemId) -> Route {
        self.resources
            .origin
            .filter(|origin| origin.instance == id)
            .map_or(Route::Instances, |origin| origin.return_route)
    }

    pub(super) fn resource_install_footer(
        &self,
        issue: Option<&InstallIssue>,
        pack_job: Option<ItemId>,
        download_only: bool,
        cx: &Context<Self>,
        install: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let installed = matches!(issue, Some(InstallIssue::ProjectInstalled));
        let action = match (installed, download_only) {
            (true, true) => tr!("已下载"),
            (true, false) => tr!("已安装"),
            (false, true) => tr!("下载到实例"),
            (false, false) => self.resources.kind.install_action(),
        };
        let footer = column()
            .gap(SPACE_S2)
            .flex_shrink_0()
            .px(DESKTOP_INSPECTOR_PADDING)
            .py(SPACE_S3)
            .border_t(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx));
        let job = pack_job.or_else(|| {
            matches!(issue, Some(InstallIssue::Busy))
                .then(|| self.resources.target_id(cx))
                .flatten()
        });

        if let Some((id, (label, tone, fraction))) =
            job.and_then(|id| self.download_feedback(id).map(|feedback| (id, feedback)))
        {
            let action = if matches!(tone, StatusTone::Danger) {
                tr!("查看错误")
            } else {
                tr!("查看进度")
            };

            let caption = fraction.map_or(label.clone(), |fraction| {
                format!("{label} - {:.0}%", fraction * 100.)
            });
            return footer
                .child(status(caption, tone, cx))
                .children(fraction.map(|fraction| {
                    progress("resource-download-bar", tr!("下载文件进度"), fraction, cx)
                        .h(INSTALL_TILE_METER_HEIGHT)
                }))
                .child(
                    row().justify_end().child(
                        Button::new("resource-download-status", action)
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open_download(id, window, cx)
                            })),
                    ),
                );
        }

        let staged = self.appearance.staged;
        let ready = issue.is_none();
        let button = if staged {
            stage_action("resource-install", action, installed, ready, cx)
        } else {
            Button::new("resource-install", action)
                .tile()
                .variant(ButtonVariant::Primary)
        };

        footer
            .children(issue.map(|issue| {
                status(
                    issue.message(),
                    if installed {
                        StatusTone::Success
                    } else {
                        StatusTone::Warning
                    },
                    cx,
                )
            }))
            .child(
                row().justify_end().child(
                    button
                        .state(ButtonState::disabled_if(issue.is_some()))
                        .on_click(
                            cx.listener(move |view, _, window, cx| install(view, window, cx)),
                        ),
                ),
            )
    }
}

pub(super) fn cached_data_pack(
    target: &Instance,
    directory: &Path,
    project: &str,
    version: &str,
) -> Option<PathBuf> {
    target
        .assets
        .iter()
        .find(|item| {
            item.record.kind == ContentKind::DataPack
                && item.record.world.is_none()
                && item.record.release.as_ref().is_some_and(|release| {
                    release.project_id == project && release.version_id == version
                })
        })
        .map(|item| {
            directory
                .join("game")
                .join(PackDirectory::DataPacks.name())
                .join(&item.record.filename)
        })
}
