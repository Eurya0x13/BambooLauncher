use super::*;
use crate::minecraft;

impl AppShell {
    pub(super) fn mobile_actions(
        &self,
        instance: &Instance,
        busy: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = instance.id;
        let actions = row().flex_wrap();
        let Some(dir) = instance.directory.as_ref() else {
            return actions;
        };
        if instance.shared_directory.is_some() {
            return actions;
        }
        let internal = minecraft::private_data_dir().is_ok_and(|root| dir.starts_with(root));
        let label = if internal {
            tr!("移至外部存储")
        } else {
            tr!("移至内部存储")
        };
        actions.child(Button::new("move-game",label).tile().variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(busy))
            .on_click(cx.listener(move |view,_,win,cx|{
                view.confirm(tr!("迁移游戏目录"),tr!("迁移此隔离实例的全部数据，校验通过后移除原目录。两种应用存储均会随卸载清除。").into(),
                    vec![label.to_string()],label,ButtonVariant::Primary,win,cx,
                    move |v,_,cx|v.move_game(id,internal,cx));
            })))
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
        self.notify_message(tr!("迁移中，请勿退出启动器。"), cx);
        let from = source.clone();
        let work = cx
            .background_executor()
            .spawn(async move { minecraft::android_storage::relocate(&from, &root) });
        cx.spawn(async move |view, cx| {
            let moved = work.await;
            let _ = view.update(cx, |v, cx| {
                v.repairing.remove(&source);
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
                    Err(e) => v.notify_error(format!("{e:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
