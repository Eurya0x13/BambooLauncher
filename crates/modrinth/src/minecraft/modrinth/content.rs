use std::{path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result, ensure};

use super::{
    ContentKind, ContentRecord, ContentRelease, ProjectType, StagedContent, Version, checked_id,
    stage_content_file,
};
use crate::minecraft::{Control, files::FileSpec};

pub fn shader_loader_name(code: &str) -> &str {
    match code {
        "iris" => "Iris",
        "optifine" => "OptiFine",
        "canvas" => "Canvas",
        "vanilla" => tr!("原版核心光影"),
        name => name,
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ContentRequest {
    pub directory: PathBuf,
    pub kind: ContentKind,
    pub world: Option<String>,
    pub cached_file: Option<PathBuf>,
    pub game: String,
    pub title: String,
    pub version: Arc<Version>,
}

pub fn stage_content(request: ContentRequest, control: &Control) -> Result<StagedContent> {
    control.checkpoint()?;
    let version = &request.version;
    ensure!(
        request.world.is_none() || request.kind == ContentKind::DataPack,
        tr!("只有数据包可选目标存档")
    );
    checked_id(&version.project_id)?;
    checked_id(&version.id)?;
    ensure!(
        version.supports_content(request.kind, &request.game),
        tr_format!("内容版本不兼容 Minecraft {}", request.game)
    );
    let file = version
        .download_file(ProjectType::Content(request.kind))
        .context(tr!("此版本没有可下载的 ZIP"))?;
    let spec = FileSpec::new(
        PathBuf::from(&file.filename),
        file.filename.clone(),
        file.url.clone(),
        file.hashes.sha1.clone(),
        Some(file.size),
    );
    let record = ContentRecord {
        kind: request.kind,
        folder: request.kind.directory(&version.loaders),
        world: request.world,
        name: request.title,
        filename: file.filename.clone(),
        release: Some(ContentRelease {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            version: version.version_number.clone(),
        }),
    };

    stage_content_file(
        &request.directory,
        record,
        request.cached_file.as_deref(),
        &spec,
        control,
    )
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/modrinth/content.rs"]
mod tests;
