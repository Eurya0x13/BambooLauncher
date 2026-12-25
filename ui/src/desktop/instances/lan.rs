use super::storage::size;
use super::*;
use crate::desktop::widgets::dialog_item;
use crate::{
    design_system::{loading_indicator, progress, text_field_on},
    minecraft::lan::{self, Profile, Progress, Scope},
};
use gpui_kit::{ClipboardItem, Image, ImageFormat, PathPromptOptions, img};
use std::{net::Ipv4Addr, path::PathBuf, sync::Arc, time::Duration};
use uuid::Uuid;

const PAGE: usize = 6;

pub(super) struct Panel {
    id: Uuid,
    input: Entity<InputState>,
    phase: Phase,
    activity: Progress,
}

impl Panel {
    pub(super) fn pairing_image(&self) -> Option<Arc<Image>> {
        match &self.phase {
            Phase::Sharing(_, image) => Some(image.clone()),
            _ => None,
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.activity.cancel();
    }
}

enum Phase {
    Setup {
        content: bool,
        saves: bool,
        addresses: Vec<Ipv4Addr>,
        index: usize,
    },
    Code,
    Busy(&'static str, u64),
    Sharing(lan::Share, Arc<Image>),
    Review(Box<lan::Review>, usize),
    Error(String),
    Done(String),
}

enum Job {
    Host(Scope, Ipv4Addr),
    Review(String),
    Receive(Box<lan::Review>),
}
impl Job {
    fn run(self, root: PathBuf, profile: Profile, activity: Progress) -> anyhow::Result<Phase> {
        Ok(match self {
            Self::Host(scope, ip) => {
                let host = lan::share(root, profile, scope, ip, activity)?;
                let qr = Image::from_bytes(ImageFormat::Png, lan::qr_png(&host.invitation)?);
                Phase::Sharing(host, Arc::new(qr))
            }
            Self::Review(code) => {
                Phase::Review(Box::new(lan::inspect(root, &profile, &code, &activity)?), 0)
            }
            Self::Receive(review) => {
                anyhow::ensure!(
                    review.matches(&root, &profile),
                    tr!("本地文件在核对后发生了变化，请重新核对。")
                );
                let result = review.receive(&activity)?;
                if !result.confirmed {
                    return Ok(Phase::Done(
                        tr!("接收已完成，发送端未确认。下次同步可能需要另存副本。").into(),
                    ));
                }

                Phase::Done(tr_format!(
                    "已接收 {} 个文件，实际传输 {}，另存 {} 个世界。",
                    result.files,
                    size(result.received),
                    result.copies.len()
                ))
            }
        })
    }
}

impl AppShell {
    fn open_lan(&mut self, send: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = Uuid::new_v4();
        self.detail.lan = Some(Panel {
            id,
            input: input("粘贴发送端配对码", window, cx, |_, _| {}),
            phase: if send {
                Phase::Busy(tr!("正在读取局域网地址"), 0)
            } else {
                Phase::Code
            },
            activity: Progress::default(),
        });

        if send {
            let read = cx
                .background_executor()
                .spawn(async move { lan::addresses() });
            cx.spawn(async move |view, cx| {
                let result = read.await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(panel) = view.detail.lan.as_mut().filter(|p| p.id == id) {
                        panel.phase = match result {
                            Ok(addresses) => Phase::Setup {
                                content: true,
                                saves: false,
                                addresses,
                                index: 0,
                            },
                            Err(e) => Phase::Error(format!("{e:#}")),
                        };
                        view.detail.lan_scroll.scroll_to_bottom();
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.detail.lan_scroll.scroll_to_bottom();
        }

        cx.notify();
    }

    fn lan_job(&mut self, id: ItemId, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(root) = instance.content_directory().map(PathBuf::from) else {
            return;
        };

        let Some(panel) = self.detail.lan.as_mut() else {
            return;
        };

        let profile = Profile {
            version: instance.version.clone(),
            loader: instance.loader,
            build: instance.build.clone(),
        };
        let token = panel.id;
        let activity = panel.activity.clone();
        let applying = matches!(job, Job::Receive(_));

        panel.phase = match &job {
            Job::Host(..) => Phase::Busy(tr!("正在整理传输文件"), 0),
            Job::Review(_) => Phase::Busy(tr!("正在核对两端文件"), 0),
            Job::Receive(r) => Phase::Busy(tr!("正在接收并校验文件"), r.network),
        };
        let path = root.clone();
        self.repairing.insert(root.clone());
        let task = cx
            .background_executor()
            .spawn(async move { job.run(path, profile, activity) });
        cx.spawn_in(window, async move |view, cx| {
            let outcome = task.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.repairing.remove(&root);

                if applying && outcome.is_ok() {
                    if store::reload_instance_contents(&mut view.library, id) != 0 {
                        view.notify_warning(
                            tr!("接收成功，部分内容未能重新加载，请重新打开实例。"),
                            cx,
                        );
                    }

                    view.sync_shared_content(id, window, cx);

                    if view.detail.instance == Some(id) {
                        view.detail.storage = None;
                        view.detail.health = None;
                    }
                }

                if let Some(panel) = view.detail.lan.as_mut().filter(|p| p.id == token) {
                    panel.phase = outcome.unwrap_or_else(|e| Phase::Error(format!("{e:#}")));

                    if matches!(panel.phase, Phase::Sharing(..) | Phase::Review(..)) {
                        view.detail.lan_scroll.scroll_to_bottom();
                    }
                } else if applying && let Ok(Phase::Done(message)) = outcome {
                    view.notify_success(message, cx);
                }

                cx.notify();
            });
        })
        .detach();

        // The transfer thread publishes byte counters, never direct GPUI calls.
        cx.spawn(async move |view, cx| {
            let mut bytes = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let keep = view.update(cx, |view, cx| {
                    let Some(p) = view.detail.lan.as_mut().filter(|p| p.id == token) else {
                        return false;
                    };

                    if view.route != Route::Detail(id) {
                        view.detail.lan = None;
                        return false;
                    }

                    match &p.phase {
                        Phase::Sharing(s, _) if s.stopped() => {
                            p.phase = if s.completed() {
                                Phase::Done(tr!("接收方已完成传输").into())
                            } else {
                                Phase::Error(tr!("配对已结束，请重新生成配对码。").into())
                            };
                            cx.notify();
                            return false;
                        }
                        Phase::Sharing(..) | Phase::Busy(..) => {}
                        _ => return false,
                    }

                    let now = p.activity.bytes();
                    if now != bytes {
                        bytes = now;
                        cx.notify();
                    }

                    true
                });

                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn lan_read_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.detail.lan else {
            return;
        };

        let id = panel.id;
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择配对二维码").into()),
        });

        cx.spawn_in(window, async move |view, cx| {
            let result = match pick.await {
                Ok(Ok(Some(mut paths))) => {
                    let Some(path) = paths.pop() else {
                        return;
                    };

                    cx.background_executor()
                        .spawn(async move {
                            #[cfg(target_os = "android")]
                            let source =
                                crate::minecraft::world::WorldSource::from_document_picker(path)?;
                            #[cfg(target_os = "android")]
                            let path = source.path();
                            #[cfg(not(target_os = "android"))]
                            let path = path.as_path();

                            lan::invitation_from_image(path)
                        })
                        .await
                }
                Ok(Ok(None)) => return,
                _ => Err(anyhow::anyhow!(tr!("未能打开文件选择器。"))),
            };

            let _ = view.update_in(cx, |view, window, cx| {
                if let Some(panel) = view
                    .detail
                    .lan
                    .as_ref()
                    .filter(|p| p.id == id && matches!(p.phase, Phase::Code))
                {
                    match result {
                        Ok(code) => panel
                            .input
                            .update(cx, |state, cx| state.set_value(code, window, cx)),
                        Err(e) => view.notify_error(e.to_string(), cx),
                    }

                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn lan_panel(&self, instance: &Instance, compact: bool, cx: &Context<Self>) -> Div {
        let id = instance.id;
        let busy = self.instance_busy(id);
        let mut body = column().gap(SPACE_S2);

        let Some(panel) = self.detail.lan.as_ref() else {
            return body
                .child(
                    dialog_item(
                        "lan-send",
                        IconName::Upload,
                        tr!("发送"),
                        tr!("选择要分享的内容并生成配对码"),
                        cx,
                    )
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(|v, _, w, cx| v.open_lan(true, w, cx))),
                )
                .child(
                    dialog_item(
                        "lan-get",
                        IconName::Download,
                        tr!("接收"),
                        tr!("输入配对码或识别二维码，核对要接收的文件"),
                        cx,
                    )
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(|v, _, w, cx| v.open_lan(false, w, cx))),
                )
                .child(TEXT_CAPTION.apply(muted(
                    tr!("在相同游戏和加载器版本的实例间传输内容，保留本机设置。"),
                    cx,
                )));
        };

        let active = matches!(panel.phase, Phase::Busy(..) | Phase::Sharing(..));
        let header = if cfg!(target_os = "android") || active {
            let label = if active { tr!("取消") } else { tr!("关闭") };
            Button::new("lan-close", label)
                .tile()
                .variant(ButtonVariant::Outline)
        } else {
            Button::labeled_icon("lan-close", tr!("返回"), IconName::ArrowLeft)
                .variant(ButtonVariant::Ghost)
        };
        let header = row()
            .when(active || cfg!(target_os = "android"), |el| el.justify_end())
            .child(header.on_click(cx.listener(|v, _, _, cx| {
                v.detail.lan = None;
                reset_scroll(&v.detail.lan_scroll);
                cx.notify();
            })));

        body = body.child(header);

        if instance.shared_directory.is_some() {
            body = body.child(status(
                tr!("该实例使用共享目录，文件变动会影响其他共享实例。"),
                StatusTone::Warning,
                cx,
            ));
        }

        match &panel.phase {
            Phase::Setup {
                content,
                saves,
                addresses,
                index,
            } => {
                let ip = addresses[*index];
                let scope = match (*content, *saves) {
                    (true, true) => Scope::Both,
                    (false, true) => Scope::Worlds,
                    _ => Scope::Content,
                };
                let mut settings = row()
                    .gap(SPACE_S2)
                    .flex_wrap()
                    .child(tool_option(
                        "lan-content",
                        tr!("模组、资源包和光影"),
                        *content,
                        false,
                        cx.listener(|v, value, _, cx| {
                            if let Some(Panel {
                                phase: Phase::Setup { content, .. },
                                ..
                            }) = &mut v.detail.lan
                            {
                                *content = *value;
                                cx.notify();
                            }
                        }),
                    ))
                    .child(tool_option(
                        "lan-worlds",
                        tr!("包含存档"),
                        *saves,
                        false,
                        cx.listener(|v, value, _, cx| {
                            if let Some(Panel {
                                phase: Phase::Setup { saves, .. },
                                ..
                            }) = &mut v.detail.lan
                            {
                                *saves = *value;
                                cx.notify();
                            }
                        }),
                    ));

                let mut address = field_row(tr!("发送地址"), ip.to_string(), cx);
                if addresses.len() > 1 {
                    let switch = Button::new("lan-addr", tr!("切换网卡"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(Panel {
                                phase:
                                    Phase::Setup {
                                        index, addresses, ..
                                    },
                                ..
                            }) = &mut v.detail.lan
                            {
                                *index = (*index + 1) % addresses.len();
                                cx.notify();
                            }
                        }));
                    if cfg!(target_os = "android") {
                        settings = settings.child(switch);
                    } else {
                        address = row().child(div().flex_1().child(address)).child(switch);
                    }
                }

                body.child(settings)
                    .child(address)
                    .child(TEXT_CAPTION.apply(muted(
                        tr!(
                            "只分享模组 JAR、资源包和光影 ZIP 及选中的世界，不含启动器账户与配置。"
                        ),
                        cx,
                    )))
                    .child(
                        Button::new("lan-share", tr!("生成配对码"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(busy || !(*saves || *content)))
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.lan_job(id, Job::Host(scope, ip), window, cx)
                            })),
                    )
            }
            Phase::Sharing(s, image) => {
                let code = s.invitation.clone();

                body.child(
                    row()
                        .gap(SPACE_S3)
                        .flex_wrap()
                        .when(!compact, |row| {
                            row.child(img(image.clone()).size(METRIC_LAN_CODE).flex_shrink_0())
                        })
                        .child(
                            column()
                                .gap(SPACE_S2)
                                .flex_1()
                                .min_w_0()
                                .child(TEXT_BODY.apply(div().child(tr_format!(
                                    "{} 个文件，共 {}",
                                    s.files,
                                    size(s.bytes)
                                ))))
                                .child(muted(tr_format!("已发送 {}", size(s.progress.bytes())), cx))
                                .child(TEXT_CAPTION.apply(muted(
                                    tr!(
                                        "配对码有效期 10 分钟，只发给可信设备。离开页面会停止分享。"
                                    ),
                                    cx,
                                )))
                                .child(
                                    Button::new("lan-copy", tr!("复制配对码"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                code.clone(),
                                            ));
                                            view.notify_success(tr!("已复制"), cx);
                                        })),
                                ),
                        ),
                )
            }
            Phase::Code => body
                .child(text_field_on(
                    "lan-code",
                    tr!("配对码"),
                    &panel.input,
                    None,
                    if cfg!(target_os = "android") {
                        self.appearance.workspace_surface(cx)
                    } else {
                        palette(cx).canvas
                    },
                    cx,
                ))
                .child(
                    row()
                        .gap(SPACE_S2)
                        .flex_wrap()
                        .child(
                            Button::new("lan-image", tr!("识别二维码图片"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|v, _, w, cx| v.lan_read_image(w, cx))),
                        )
                        .child(
                            Button::new("lan-review", tr!("核对文件"))
                                .tile()
                                .variant(ButtonVariant::Primary)
                                .state(ButtonState::disabled_if(
                                    busy || panel.input.read(cx).value().trim().is_empty(),
                                ))
                                .on_click(cx.listener(move |v, _, window, cx| {
                                    if let Some(p) = &v.detail.lan {
                                        let code = p.input.read(cx).value().trim().to_owned();
                                        v.lan_job(id, Job::Review(code), window, cx);
                                    }
                                })),
                        ),
                ),
            Phase::Busy(text, total) => {
                body = body.child(loading_indicator("lan-wait", *text, cx));

                if *total > 0 {
                    body = body
                        .child(field_row(
                            tr!("已接收"),
                            format!("{} / {}", size(panel.activity.bytes()), size(*total)),
                            cx,
                        ))
                        .child(progress(
                            "lan-progress",
                            tr!("传输进度"),
                            (panel.activity.bytes() as f32 / *total as f32).min(1.),
                            cx,
                        ));
                }

                body
            }
            Phase::Error(e) => body.child(status(e.clone(), StatusTone::Danger, cx)),
            Phase::Done(message) => body.child(status(message.clone(), StatusTone::Success, cx)),
            Phase::Review(r, page) => self.lan_review(body, id, busy, r, *page, cx),
        }
    }
}

impl AppShell {
    fn lan_review(
        &self,
        mut body: Div,
        id: ItemId,
        busy: bool,
        r: &lan::Review,
        page: usize,
        cx: &Context<Self>,
    ) -> Div {
        body = body
            .child(field_row(tr!("需要传输"), size(r.network), cx))
            .child(field_row(tr!("断点复用"), size(r.resumed), cx))
            .child(TEXT_CAPTION.apply(muted(
                tr_format!(
                    "接收 {} 项，跳过相同文件 {} 项，保留本地 {} 项。",
                    r.files.len(),
                    r.unchanged,
                    r.skipped.len()
                ),
                cx,
            )));
        let count = r.files.len() + r.skipped.len() + r.copies.len() + r.updates.len();
        let pages = count.div_ceil(PAGE).max(1);

        for (action, name) in r
            .updates
            .iter()
            .map(|s| (tr!("先备份再更新"), s))
            .chain(r.copies.iter().map(|s| (tr!("另存副本"), s)))
            .chain(r.skipped.iter().map(|s| (tr!("保留本地"), s)))
            .chain(r.files.iter().map(|s| (tr!("接收"), s)))
            .skip(page * PAGE)
            .take(PAGE)
        {
            let entry = if cfg!(target_os = "android") {
                TEXT_CAPTION.apply(div().child(format!("{action} - {name}")))
            } else {
                let colors = palette(cx);
                column()
                    .gap(SPACE_S1)
                    .px(SPACE_S3)
                    .py(SPACE_S2)
                    .bg(colors.canvas)
                    .g2(Curve::Control)
                    .child(TEXT_CAPTION.apply(muted(action, cx)))
                    .child(TEXT_LABEL.apply(div().child(name.to_string())))
            };
            body = body.child(entry);
        }

        if pages > 1 {
            body = body.child(
                row()
                    .gap(SPACE_S2)
                    .child(
                        Button::new("lan-prev", tr!("上一页"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(page == 0))
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(Panel {
                                    phase: Phase::Review(_, p),
                                    ..
                                }) = &mut v.detail.lan
                                {
                                    *p = p.saturating_sub(1);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(muted(format!("{} / {pages}", page + 1), cx))
                    .child(
                        Button::new("lan-next", tr!("下一页"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(page + 1 >= pages))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(Panel {
                                    phase: Phase::Review(_, p),
                                    ..
                                }) = &mut v.detail.lan
                                {
                                    *p = (*p + 1).min(pages - 1);
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }

        body.child(TEXT_CAPTION.apply(muted(
            tr!("模组可以运行代码。仅接收来自可信设备的文件。"),
            cx,
        )))
        .child(
            Button::new(
                "lan-confirm",
                if r.files.is_empty() {
                    tr!("完成核对")
                } else {
                    tr!("确认接收")
                },
            )
            .tile()
            .variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(busy))
            .on_click(cx.listener(move |v, _, window, cx| {
                if v.instance_busy(id) {
                    return;
                }

                if let Some(p) = &mut v.detail.lan
                    && matches!(p.phase, Phase::Review(..))
                    && let Phase::Review(r, _) = std::mem::replace(&mut p.phase, Phase::Code)
                {
                    v.lan_job(id, Job::Receive(r), window, cx);
                }
            })),
        )
    }
}
