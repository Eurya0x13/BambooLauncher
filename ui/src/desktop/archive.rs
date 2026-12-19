use super::app_shell::AppShell;
use gpui_kit::{Context, Window};
use std::path::{Path, PathBuf};

impl AppShell {
    pub(super) fn export_archive(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        writer: impl FnOnce(&Path) -> anyhow::Result<PathBuf> + Send + 'static,
    ) {
        if self.archive_exporting {
            return;
        }

        self.archive_exporting = true;
        cx.notify();
        #[cfg(not(target_os = "android"))]
        let folder = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("选择导出目录").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result: anyhow::Result<Option<String>> = async {
                #[cfg(not(target_os = "android"))]
                let Some(folder) = folder
                    .await
                    .map_err(|_| anyhow::anyhow!(tr!("无法打开文件选择器")))??
                    .and_then(|paths| paths.into_iter().next())
                else {
                    return Ok(None);
                };

                let write = cx.background_executor().spawn(async move {
                    #[cfg(target_os = "android")]
                    {
                        let temp = tempfile::tempdir_in(crate::minecraft::data_dir()?)?;
                        let path = writer(temp.path())?;
                        bamboo_core::android::publish_pack_export(&path)
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let path = writer(&folder)?;
                        anyhow::Ok(path.display().to_string())
                    }
                });
                write.await.map(Some)
            }
            .await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.archive_exporting = false;

                match result {
                    Ok(None) => (),
                    Ok(Some(path)) => view.notify_success(tr_format!("已导出到 {}", path), cx),
                    Err(error) => {
                        view.notify_error(tr_format!("导出失败 - {error:#}", error = error), cx)
                    }
                }

                cx.notify();
            });
        })
        .detach();
    }
}
