use gpui_kit::{Context, ParentElement as _, PathPromptOptions, Styled as _, Window};

use crate::{
    design_system::{Button, ButtonState, ButtonVariant, ControlSize, IconName, tokens::*},
    desktop::{staging::chip_face, widgets::menu},
    minecraft::world::{WorldRequest, WorldSource},
};

use super::{AppShell, ItemId, ResourceKind, Route, row};

impl AppShell {
    pub(super) fn world_import_actions(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let target = self.resources.target(&self.library, cx);
        let disabled = target
            .is_none_or(|instance| instance.directory.is_none() || self.instance_busy(instance.id));

        row()
            .gap(SPACE_S2)
            .child(
                Button::new("world-import-zip", tr!("导入 ZIP"))
                    .tile()
                    .size(ControlSize::Medium)
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(disabled))
                    .on_click(
                        cx.listener(|view, _, window, cx| view.pick_world(false, window, cx)),
                    ),
            )
            .child(
                Button::new("world-import-folder", tr!("导入存档文件夹"))
                    .tile()
                    .size(ControlSize::Medium)
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(disabled))
                    .on_click(cx.listener(|view, _, window, cx| view.pick_world(true, window, cx))),
            )
    }

    pub(super) fn world_import_menu(&self, cx: &Context<Self>) -> gpui_kit::AnyElement {
        let target = self.resources.target(&self.library, cx);
        let ready =
            target.is_some_and(|item| item.directory.is_some() && !self.instance_busy(item.id));
        let owner = cx.weak_entity();
        let trigger = chip_face("world-import-chip", tr!("导入本地存档"), false, cx)
            .state(ButtonState::disabled_if(!ready));

        menu::attach(
            "world-import",
            trigger,
            gpui_kit::MouseButton::Left,
            tr!("导入本地存档").to_owned(),
            move |popup, cx| {
                [
                    (false, tr!("导入 ZIP"), IconName::Package),
                    (true, tr!("导入存档文件夹"), IconName::FolderOpen),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (folder, label, glyph))| {
                    let owner = owner.clone();

                    menu::entry(
                        index,
                        label,
                        glyph,
                        false,
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.pick_world(folder, window, cx);
                            });
                        },
                    )
                })
                .collect()
            },
        )
    }

    fn pick_world(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.resources.target_id(cx) else {
            return;
        };

        let prompt = if folder {
            tr!("选择世界存档文件夹")
        } else {
            tr!("选择世界存档 ZIP")
        };

        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some(prompt.into()),
        });

        cx.spawn_in(window, async move |view, cx| {
            let source = match selection.await {
                Ok(Ok(Some(mut paths))) => paths
                    .pop()
                    .map(|path| {
                        #[cfg(target_os = "android")]
                        return WorldSource::from_document_picker(path);
                        #[cfg(not(target_os = "android"))]
                        Ok::<_, anyhow::Error>(path.into())
                    })
                    .transpose(),
                Ok(Ok(None)) => Ok(None),
                _ => Err(anyhow::anyhow!(tr!("未能打开存档选择器"))),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                if view.route != Route::Resources
                    || view.resources.kind != ResourceKind::World
                    || view.resources.target_id(cx) != Some(id)
                {
                    return;
                }

                match source {
                    Ok(Some(source)) => view.confirm_world_import(id, source, window, cx),
                    Ok(None) => {}
                    Err(error) => view.notify_error(error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    fn confirm_world_import(
        &mut self,
        id: ItemId,
        source: WorldSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self
            .library
            .instance(id)
            .filter(|_| !self.instance_busy(id))
        else {
            return;
        };

        let Some(instance) = target.content_directory().map(std::path::Path::to_owned) else {
            return;
        };

        let filename = source.path().file_name().map_or_else(
            || tr!("所选存档").into(),
            |name| name.to_string_lossy().into_owned(),
        );
        let description = tr_format!(
            "将「{filename}」导入到「{}」",
            target.name,
            filename = filename
        );
        let origin = self.resource_return_route(id);
        let request = WorldRequest { instance, source };

        self.confirm(
            tr!("导入世界存档"),
            description,
            vec![tr_format!("目标版本 - Minecraft {}", target.version)],
            tr!("导入"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.import_world(id, request, origin, window, cx),
        );
    }
}
