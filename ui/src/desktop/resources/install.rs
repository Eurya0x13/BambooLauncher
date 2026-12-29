use std::path::{Path, PathBuf};

use super::{Instance, ItemId, ResourcesView, Route, WorldSave};
use crate::minecraft::modrinth::{ContentKind, PackDirectory};
use gpui_kit::App;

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

impl ResourcesView {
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
}

pub(super) fn installed_content(
    target: &Instance,
    kind: ContentKind,
    project: &str,
    world: Option<&WorldSave>,
) -> bool {
    let folder = world.map(|save| save.record.folder.as_str());
    target
        .assets
        .iter()
        .any(|item| item.record.matches_project(kind, project, folder))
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
            item.record
                .matches_project(ContentKind::DataPack, project, None)
                && item
                    .record
                    .release
                    .as_ref()
                    .is_some_and(|release| release.version_id == version)
        })
        .map(|item| {
            directory
                .join("game")
                .join(PackDirectory::DataPacks.name())
                .join(&item.record.filename)
        })
}
