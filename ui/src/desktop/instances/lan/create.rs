use super::*;
use crate::desktop::create::version_kind;
use crate::minecraft::{self, InstalledVersion, Version};

pub(super) struct Install {
    review: Box<lan::NewReview>,
    instance: Instance,
    job: minecraft::Job<(Version, InstalledVersion)>,
}

impl Install {
    pub(super) fn render(&self, body: Div, cx: &App) -> Div {
        let state = self.job.progress();
        body.child(loading_indicator("lan-install", state.stage.label(), cx))
            .children(state.fraction().map(|fraction| {
                progress(
                    "lan-install-progress",
                    tr!("安装进度"),
                    fraction.min(1.),
                    cx,
                )
            }))
    }
}

pub(super) fn summary(body: Div, profile: &Profile, cx: &App) -> Div {
    let loader = match &profile.build {
        Some(build) => format!("{} {build}", profile.loader.label()),
        None => profile.loader.label().to_owned(),
    };
    body.child(
        Section::on(palette(cx).inset_surface())
            .child(SettingRow::entry(tr!("游戏版本"), &profile.version, cx))
            .child(SettingRow::entry(tr!("加载器"), &loader, cx))
            .build(),
    )
    .child(TEXT_SETTINGS_SUPPORTING.apply(muted(
        tr!("将新建独立实例。缺少的游戏和加载器会从本机配置的下载源获取。"),
        cx,
    )))
}

fn profile_matches(instance: &Instance, profile: &Profile) -> bool {
    instance.directory.is_some()
        && instance.version == profile.version
        && instance.loader == profile.loader
        && instance.build == profile.build
}

fn publish(
    mut instance: Instance,
    review: lan::NewReview,
    progress: &Progress,
) -> anyhow::Result<(Instance, lan::Outcome)> {
    let profile = review.profile();
    anyhow::ensure!(
        instance.version == profile.version
            && instance.loader == profile.loader
            && instance.build == profile.build,
        tr!("两端 Minecraft 版本、加载器或加载器版本不一致。")
    );
    let destination = minecraft::data_dir()?
        .join("instances")
        .join(format!("instance-{}", Uuid::new_v4()));
    review.receive_with(progress, |staged| {
        instance.directory = Some(store::finish_migration(&instance, staged, &destination)?);
        Ok(instance)
    })
}

impl AppShell {
    pub(super) fn inspect_lan_import(&mut self, code: String, cx: &mut Context<Self>) {
        let Some(panel) = self
            .detail
            .lan
            .as_mut()
            .filter(|p| p.new_instance && matches!(p.phase, Phase::Code))
        else {
            return;
        };
        let id = panel.id;
        let activity = panel.activity.clone();
        panel.phase = Phase::Busy(tr!("正在核对两端文件"), 0);
        reset_scroll(&self.detail.lan_scroll);
        let read = cx.background_executor().spawn(async move {
            lan::inspect_new(&minecraft::data_dir()?.join("instances"), &code, &activity)
        });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(p) = view.detail.lan.as_mut().filter(|p| p.id == id) {
                    p.phase = match result {
                        Ok(review) => Phase::New(Box::new(review), 0),
                        Err(error) => Phase::Error(format!("{error:#}")),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn install_lan_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self
            .detail
            .lan
            .as_mut()
            .filter(|p| matches!(p.phase, Phase::New(..)))
        else {
            return;
        };
        let Phase::New(review, _) = std::mem::replace(&mut panel.phase, Phase::Code) else {
            return;
        };
        let profile = review.profile();
        let name = format!("Minecraft {} · {}", profile.version, profile.loader.label());
        let unique = (1..)
            .map(|i| {
                if i == 1 {
                    name.clone()
                } else {
                    format!("{name} ({i})")
                }
            })
            .find(|name| !self.library.instances.iter().any(|item| item.name == *name))
            .unwrap();
        let mut instance = Instance::new(
            self.library.allocate_id(),
            unique,
            profile.version.clone(),
            profile.loader,
            profile.build.clone(),
        );
        instance.home_scene = Some(self.draft_island().key());
        reset_scroll(&self.detail.lan_scroll);

        if self.library.local_game_versions.contains(&profile.version)
            && let Some(local) = self
                .library
                .instances
                .iter()
                .find(|i| profile_matches(i, profile) && i.launch_version.is_some())
        {
            instance.version_kind = local.version_kind;
            instance.java_requirement = local.java_requirement;
            instance.launch_version = local.launch_version.clone();
            self.receive_lan_import(instance, review, window, cx);
            return;
        }

        let settings = &self.game_settings.saved;
        let result = minecraft::Job::start_lan_install(
            profile.clone(),
            settings.download_source,
            settings.game.java.clone(),
        );
        let Some(panel) = &mut self.detail.lan else {
            return;
        };
        let id = panel.id;
        panel.phase = match result {
            Ok(job) => Phase::Installing(Box::new(Install {
                review,
                instance,
                job,
            })),
            Err(error) => Phase::Error(format!("{error:#}")),
        };
        cx.notify();

        // The panel owns the install job. Closing it cancels downloads and drops the staging area.
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let pending = view.update_in(cx, |view, window, cx| {
                    let Some(p) = view.detail.lan.as_mut().filter(|p| p.id == id) else {
                        return false;
                    };
                    let Phase::Installing(install) = &p.phase else {
                        return false;
                    };
                    cx.notify();
                    let Some(result) = install.job.result() else {
                        return true;
                    };
                    match result {
                        Err(error) => p.phase = Phase::Error(format!("{error:#}")),
                        Ok((version, runtime)) => {
                            let Phase::Installing(install) =
                                std::mem::replace(&mut p.phase, Phase::Code)
                            else {
                                return false;
                            };
                            let Install {
                                mut instance,
                                review,
                                ..
                            } = *install;
                            instance.version_kind = Some(version_kind(&version));
                            instance.java_requirement = runtime.required_java;
                            instance.launch_version = Some(runtime.launch_version);
                            view.receive_lan_import(instance, review, window, cx);
                        }
                    }
                    false
                });
                if !matches!(pending, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn receive_lan_import(
        &mut self,
        instance: Instance,
        review: Box<lan::NewReview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.detail.lan else {
            return;
        };
        let id = panel.id;
        let activity = panel.activity.clone();
        panel.phase = Phase::Busy(tr!("正在接收并校验文件"), review.review().network);
        let task = cx
            .background_executor()
            .spawn(async move { publish(instance, *review, &activity) });
        self.watch_lan(id, cx);
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let here = view.detail.lan.as_ref().is_some_and(|p| p.id == id);
                match result {
                    Ok((instance, received)) => {
                        let new_id = instance.id;
                        let message = tr_format!("已创建实例「{}」", instance.name);
                        view.library
                            .local_game_versions
                            .insert(instance.version.clone());
                        view.insert_transferred_instance(instance, window, cx);
                        if here {
                            view.close_tool_dialog(window, cx);
                            view.reveal_created_instance(new_id, window, cx);
                            view.open_detail(new_id, window, cx);
                        }
                        if received.confirmed {
                            view.notify_success(message, cx);
                        } else {
                            view.notify_warning(
                                tr!("接收已完成，发送端未确认。下次同步可能需要另存副本。"),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        if let Some(p) = view.detail.lan.as_mut().filter(|p| p.id == id) {
                            p.phase = Phase::Error(format!("{error:#}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
