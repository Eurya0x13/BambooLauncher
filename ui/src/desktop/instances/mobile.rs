use super::*;
use crate::minecraft::{
    self,
    launch::android_advice::Advice,
    settings::{MemoryMode, MemorySetting},
};

impl AppShell {
    pub(super) fn confirm_pin(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(key) = instance
            .directory
            .as_deref()
            .and_then(|dir| dir.file_name())
            .and_then(|s| s.to_str())
            .map(str::to_owned)
        else {
            self.notify_error(tr!("实例还未安装完成"), cx);
            return;
        };

        let title = instance.name.clone();

        self.confirm(
            tr!("添加桌面快捷方式"),
            tr_format!("是否为「{}」创建桌面快捷方式？", title),
            Vec::new(),
            tr!("创建快捷方式"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, _, cx| {
                if let Err(error) = crate::android::pin(&key, &title, cx) {
                    view.notify_error(error, cx);
                }
            },
        );
    }

    pub(super) fn confirm_move_game(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self
            .library
            .instance(id)
            .filter(|instance| instance.shared_directory.is_none())
            .and_then(|instance| instance.directory.as_deref())
        else {
            return;
        };

        let internal = minecraft::private_data_dir().is_ok_and(|root| dir.starts_with(root));

        let label = if internal {
            tr!("移至外部存储")
        } else {
            tr!("移至内部存储")
        };

        self.confirm(
            tr!("迁移游戏目录"),
            tr!("迁移此隔离实例的全部数据，校验通过后移除原目录。两种应用存储均会随卸载清除。")
                .into(),
            vec![label.to_string()],
            label,
            ButtonVariant::Primary,
            window,
            cx,
            move |v, _, cx| v.move_game(id, internal, cx),
        );
    }

    fn move_game(&mut self, id: ItemId, internal: bool, cx: &mut Context<Self>) {
        if self.instance_busy(id) {
            return;
        }

        let Some(source) = self
            .library
            .instance(id)
            .filter(|i| i.shared_directory.is_none())
            .and_then(|i| i.directory.clone())
        else {
            return;
        };

        let Ok(root) = (if internal {
            minecraft::data_dir()
        } else {
            minecraft::private_data_dir()
        }) else {
            self.notify_error(tr!("未检测到可用存储。"), cx);
            return;
        };

        self.repairing.insert(source.clone());
        cx.notify();
        self.notify_message(tr!("迁移中，请勿退出启动器。"), cx);
        let from = source.clone();
        let work = cx
            .background_executor()
            .spawn(async move { minecraft::android_storage::relocate(&from, &root) });
        cx.spawn(async move |view, cx| {
            let moved = work.await;
            let _ = view.update(cx, |v, cx| {
                v.repairing.remove(&source);
                cx.notify();

                match moved {
                    Ok(path) => {
                        let home = v.library.home == Some(id);
                        if let Some(instance) = v.library.instance_mut(id) {
                            instance.directory = Some(path);

                            if home && let Err(e) = store::save_home_instance(instance) {
                                v.notify_error(e.to_string(), cx);
                                return;
                            }
                        }

                        if v.detail.instance == Some(id) {
                            v.detail.health = None;
                        }

                        v.notify_success(tr!("迁移完成"), cx);
                    }
                    Err(e) => v.notify_error(e.to_string(), cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn advice_button(
        &self,
        id: ItemId,
        a: &Advice,
        busy: bool,
        cx: &Context<Self>,
    ) -> Button {
        let lines = vec![
            if a.gpu.is_empty() {
                tr!("未识别 GPU，保持当前分辨率。").to_string()
            } else {
                a.gpu.clone()
            },
            a.measured
                .map(|fps| tr_format!("最近一次世界上屏中位数 {} FPS", fps))
                .unwrap_or_else(|| {
                    tr!(
                        "未取得足够的世界上屏样本，保持当前分辨率。开启上屏帧率浮窗后再进世界采样。"
                    )
                    .to_string()
                }),
            tr_format!("可用内存 {} MiB - 建议上限 {} MiB", a.available, a.heap),
            tr_format!("建议比例 {}% - 视距 {} 区块", a.scale, a.distance),
        ];
        let (scale, distance, heap) = (a.scale, a.distance, a.heap);

        Button::new("device-advice", tr!("设备性能建议"))
            .tile()
            .variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(busy))
            .on_click(cx.listener(move |view, _, win, cx| {
                view.confirm(
                    tr!("设备性能建议"),
                    tr!("将修改此实例的渲染比例、Java 内存上限和游戏视距。").into(),
                    lines.clone(),
                    tr!("使用建议设置"),
                    ButtonVariant::Primary,
                    win,
                    cx,
                    move |v, _, cx| {
                        if v.instance_busy(id) {
                            return;
                        }

                        let Some(instance) = v.library.instance_mut(id) else {
                            return;
                        };

                        let mut options = instance.options.clone();
                        options.render_percent = (scale != 100).then_some(scale);
                        options.memory = Some(MemorySetting {
                            mode: MemoryMode::Manual,
                            limit_mib: heap,
                        });

                        if let Err(e) = store::apply_mobile_options(instance, &options, distance) {
                            v.notify_error(format!("{e:#}"), cx);
                        } else {
                            instance.options = options;
                            v.detail.settings.remove(&id);
                            v.detail.health = None;
                            v.notify_success(tr!("已保存实例设置"), cx);
                        }
                    },
                );
            }))
    }

    pub(in crate::desktop) fn open_shortcut(
        &mut self,
        folder: String,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut found = self.library.instances.iter().filter(|instance| {
            instance
                .directory
                .as_ref()
                .and_then(|path| path.file_name())
                == Some(std::ffi::OsStr::new(&folder))
        });

        if let Some(instance) = found.next()
            && found.next().is_none()
        {
            self.launch_from(instance.id, Route::Home, None, win, cx);
        } else {
            self.notify_warning(tr!("快捷方式对应的实例不存在。"), cx);
        }
    }
}
