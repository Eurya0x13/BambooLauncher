use super::storage::size;
use super::*;
use crate::desktop::widgets::dialog_item;
use crate::{
    design_system::text_field_on,
    minecraft::lan::{self, Profile, Progress, Scope},
};
use bamboo_ui_widgets::{
    list::ListRow,
    pagination::Pagination,
    settings::{Section, Select, SettingRow},
};
use gpui_kit::{AppContext as _, ClipboardItem, Image, ImageFormat, PathPromptOptions, img};
use std::{net::Ipv4Addr, path::PathBuf, sync::Arc, time::Duration};
use uuid::Uuid;

mod create;

const PAGE: usize = 6;

struct Credentials {
    user: Entity<InputState>,
    password: Entity<InputState>,
}

pub(super) struct Panel {
    dav: Option<Credentials>,
    id: Uuid,
    input: Entity<InputState>,
    new_instance: bool,
    phase: Phase,
    activity: Progress,
}

impl Panel {
    pub(super) fn transferring(&self) -> bool {
        matches!(self.phase, Phase::Installing(_) | Phase::Busy(..))
    }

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
    WebDav,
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
    New(Box<lan::NewReview>, usize),
    Installing(Box<create::Install>),
    Error(String),
    Done(String),
}

enum Job {
    WebDav(lan::webdav::Server),
    Host(Scope, Ipv4Addr),
    Review(String),
    Receive(Box<lan::Review>),
}
impl Job {
    fn run(self, root: PathBuf, profile: Profile, activity: Progress) -> anyhow::Result<Phase> {
        Ok(match self {
            Self::WebDav(server) => {
                let result = server.sync(root, profile, &activity)?;
                Phase::Done(tr_format!(
                    "已上传 {} 个文件，下载 {} 个文件，冲突另存 {} 个世界。",
                    result.uploaded,
                    result.downloaded,
                    result.copies.len()
                ))
            }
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
    pub(super) fn open_webdav(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detail.lan = Some(Panel {
            id: Uuid::new_v4(),
            input: input("https://…", window, cx, |_, _| {}),
            new_instance: false,
            dav: Some(Credentials {
                user: cx.new(|cx| InputState::new(window, cx)),
                password: cx.new(|cx| InputState::new(window, cx).masked(true)),
            }),
            phase: Phase::WebDav,
            activity: Progress::default(),
        });
    }

    pub(super) fn open_lan(&mut self, send: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = Uuid::new_v4();
        self.detail.lan = Some(Panel {
            id,
            dav: None,
            new_instance: self.route == Route::Instances,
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
                        reset_scroll(&view.detail.lan_scroll);
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            reset_scroll(&self.detail.lan_scroll);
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
        let applying = matches!(job, Job::Receive(_) | Job::WebDav(_));

        panel.phase = match &job {
            Job::WebDav(_) => Phase::Busy(tr!("正在同步存档"), 0),
            Job::Host(..) => Phase::Busy(tr!("正在整理传输文件"), 0),
            Job::Review(_) => Phase::Busy(tr!("正在核对两端文件"), 0),
            Job::Receive(r) => Phase::Busy(tr!("正在接收并校验文件"), r.network),
        };
        reset_scroll(&self.detail.lan_scroll);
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
                    reset_scroll(&view.detail.lan_scroll);
                } else if applying && let Ok(Phase::Done(message)) = outcome {
                    view.notify_success(message, cx);
                }

                cx.notify();
            });
        })
        .detach();

        self.watch_lan(token, cx);
    }

    fn watch_lan(&self, token: Uuid, cx: &mut Context<Self>) {
        let origin = self.route;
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

                    if view.route != origin {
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

    #[cfg(target_os = "android")]
    fn lan_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.detail.lan else {
            return;
        };
        let id = panel.id;
        let (send, receive) = async_channel::bounded(1);
        if let Err(error) = bamboo_core::android::scan_lan(Box::new(move |result| {
            let _ = send.try_send(result);
        })) {
            self.notify_error(error.to_string(), cx);
            return;
        }

        cx.spawn_in(window, async move |view, cx| {
            let result = match receive.recv().await {
                Ok(Ok(Some(code))) => Ok(code),
                Ok(Err(error)) => Err(error),
                _ => return,
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.lan_code(id, result, window, cx);
            });
        })
        .detach();
    }

    fn lan_code(
        &mut self,
        id: Uuid,
        result: anyhow::Result<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self
            .detail
            .lan
            .as_ref()
            .filter(|p| p.id == id && matches!(p.phase, Phase::Code))
        else {
            return;
        };
        match result {
            Ok(code) => panel
                .input
                .update(cx, |s, cx| s.set_value(code, window, cx)),
            Err(e) => self.notify_error(e.to_string(), cx),
        }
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
                view.lan_code(id, result, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn lan_panel(
        &self,
        instance: Option<&Instance>,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ToolPanel {
        let id = instance.map(|item| item.id);
        let busy = id.is_some_and(|id| self.instance_busy(id));
        let mut body = column().gap(ui_length(SPACE_S2));

        let Some(panel) = self.detail.lan.as_ref() else {
            let rows = [
                dialog_item(
                    "lan-send",
                    IconName::Upload,
                    tr!("发送"),
                    tr!("选择要分享的内容并生成配对码"),
                    cx,
                )
                .state(ButtonState::disabled_if(busy))
                .on_click(cx.listener(|v, _, w, cx| v.open_lan(true, w, cx))),
                dialog_item(
                    "lan-get",
                    IconName::Download,
                    tr!("接收"),
                    tr!("输入配对码或识别二维码，核对要接收的文件"),
                    cx,
                )
                .state(ButtonState::disabled_if(busy))
                .on_click(cx.listener(|v, _, w, cx| v.open_lan(false, w, cx))),
                dialog_item(
                    "lan-new",
                    IconName::Plus,
                    tr!("接收到新实例"),
                    tr!("按发送端的游戏和加载器版本创建独立实例"),
                    cx,
                )
                .on_click(cx.listener(|v, _, w, cx| {
                    v.open_lan(false, w, cx);
                    if let Some(panel) = &mut v.detail.lan {
                        panel.new_instance = true;
                    }
                })),
            ];
            return ToolPanel::new(
                body.child(ListRow::group(rows, cx).with_symbols().build())
                    .child(TEXT_SETTINGS_SUPPORTING.apply(muted(
                        tr!("在相同游戏和加载器版本的实例间传输内容，保留本机设置。"),
                        cx,
                    ))),
            );
        };

        let busy = busy && !panel.new_instance;
        let active = matches!(
            panel.phase,
            Phase::Busy(..) | Phase::Sharing(..) | Phase::Installing(_)
        );
        let label = if active { tr!("取消") } else { tr!("返回") };
        let back = Button::new("lan-close", label)
            .tile()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(|v, _, window, cx| {
                if v.route == Route::Instances || v.detail.tool == Some(tools::Tool::WebDav) {
                    v.close_tool_dialog(window, cx);
                    return;
                }
                v.detail.lan = None;
                reset_scroll(&v.detail.lan_scroll);
                cx.notify();
            }));

        let mut actions = row()
            .flex_wrap()
            .justify_end()
            .gap(ui_length(SPACE_S2))
            .child(back);

        if panel.new_instance && matches!(panel.phase, Phase::Code) {
            body = body.child(
                TEXT_SETTINGS_SUPPORTING
                    .apply(muted(tr!("按发送端的游戏和加载器版本创建独立实例"), cx)),
            );
        } else if !panel.new_instance && instance.is_some_and(|i| i.shared_directory.is_some()) {
            body = body.child(status(
                tr!("该实例使用共享目录，文件变动会影响其他共享实例。"),
                StatusTone::Warning,
                cx,
            ));
        }

        let body = match &panel.phase {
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
                let settings = Section::on(palette(cx).inset_surface())
                    .child(SettingRow::check(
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
                    .child(SettingRow::check(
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

                let address = if addresses.len() > 1 {
                    let choices = addresses
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(n, address)| Choice::new(n, address.to_string()))
                        .collect::<Vec<_>>();
                    let panel_id = panel.id;
                    Select::picker(
                        None,
                        "lan-addr",
                        tr!("切换网卡"),
                        ip.to_string().into(),
                        choices,
                        *index,
                        cx.listener(move |v, selected: &usize, _, cx| {
                            if let Some(Panel {
                                id,
                                phase:
                                    Phase::Setup {
                                        index, addresses, ..
                                    },
                                ..
                            }) = &mut v.detail.lan
                                && *id == panel_id
                                && addresses.get(*selected).is_some()
                            {
                                *index = *selected;
                                cx.notify();
                            }
                        }),
                    )
                    .into_any_element()
                } else {
                    SettingRow::value(ip.to_string(), cx).into_any_element()
                };
                let body = body
                    .child(
                        settings
                            .child(SettingRow::control(tr!("发送地址"), "", address, cx))
                            .build(),
                    )
                    .child(TEXT_SETTINGS_SUPPORTING.apply(muted(
                        tr!(
                            "只分享模组 JAR、资源包和光影 ZIP 及选中的世界，不含启动器账户与配置。"
                        ),
                        cx,
                    )));
                actions = actions.child(
                    Button::new("lan-share", tr!("生成配对码"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .state(ButtonState::disabled_if(busy || !(*saves || *content)))
                        .on_click(cx.listener(move |v, _, window, cx| {
                            if let Some(id) = id {
                                v.lan_job(id, Job::Host(scope, ip), window, cx);
                            }
                        })),
                );
                body
            }
            Phase::Sharing(s, image) => {
                let code = s.invitation.clone();
                actions = actions.child(
                    Button::new("lan-copy", tr!("复制配对码"))
                        .tile()
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                            view.notify_success(tr!("已复制"), cx);
                        })),
                );
                let summary = tr_format!("{} 个文件，共 {}", s.files, size(s.bytes));
                let sent = tr_format!("已发送 {}", size(s.progress.bytes()));
                let hint = tr!("配对码有效期 10 分钟，只发给可信设备。离开页面会停止分享。");
                let details = column()
                    .gap(ui_length(SPACE_S2))
                    .flex_1()
                    .child(ListRow::label_group(
                        Some(SettingRow::label(summary, cx)),
                        Some(TEXT_SETTINGS_SUPPORTING.apply(muted(sent, cx))),
                    ))
                    .child(TEXT_SETTINGS_SUPPORTING.apply(muted(hint, cx)));
                body.child(
                    row()
                        .flex_wrap()
                        .when(!compact, |row| {
                            row.child(
                                img(image.clone())
                                    .size(ui_length(METRIC_LAN_CODE))
                                    .flex_none(),
                            )
                        })
                        .child(details),
                )
            }
            Phase::WebDav | Phase::Error(_) if panel.dav.is_some() => {
                let credentials = panel.dav.as_ref().unwrap();
                let surface = if compact {
                    self.appearance.workspace_surface(cx)
                } else {
                    palette(cx).canvas
                };
                let mut form = body.child(TEXT_SETTINGS_SUPPORTING.apply(muted(
                    tr!(
                        "为此实例准备独立目录。同步全部世界，冲突另存，不同步删除。密码仅本次使用。"
                    ),
                    cx,
                )));
                for (key, label, field) in [
                    ("dav-url", tr!("WebDAV 目录地址"), &panel.input),
                    ("dav-user", tr!("WebDAV 用户名"), &credentials.user),
                    ("dav-password", tr!("应用专用密码"), &credentials.password),
                ] {
                    form = form.child(text_field_on(key, label, field, None, surface, cx));
                }
                let label = if let Phase::Error(message) = &panel.phase {
                    form = form.child(status(message.clone(), StatusTone::Danger, cx));
                    tr!("重新同步")
                } else {
                    tr!("立即同步")
                };
                actions = actions.child(
                    Button::new("dav-sync", label)
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .state(ButtonState::disabled_if(
                            busy || panel.input.read(cx).value().trim().is_empty(),
                        ))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            let Some(id) = id else { return };
                            let Some(panel) = &mut v.detail.lan else {
                                return;
                            };
                            let Some(form) = &panel.dav else { return };
                            if panel.transferring() {
                                return;
                            }
                            match lan::webdav::Server::new(
                                &panel.input.read(cx).value(),
                                form.user.read(cx).value().to_string(),
                                form.password.read(cx).value().to_string(),
                            ) {
                                Ok(server) => {
                                    panel.activity = Progress::default();
                                    v.lan_job(id, Job::WebDav(server), w, cx);
                                }
                                Err(e) => v.notify_error(e.to_string(), cx),
                            }
                        })),
                );
                form
            }
            Phase::WebDav => body,
            Phase::Code => {
                let body = body.child(text_field_on(
                    "lan-code",
                    tr!("配对码"),
                    &panel.input,
                    None,
                    if self.appearance.compact {
                        self.appearance.workspace_surface(cx)
                    } else {
                        palette(cx).canvas
                    },
                    cx,
                ));
                let sources = row().flex_wrap().gap(ui_length(SPACE_S2)).child(
                    Button::new("lan-image", tr!("识别二维码图片"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|v, _, w, cx| v.lan_read_image(w, cx))),
                );
                #[cfg(target_os = "android")]
                let sources = sources.child(
                    Button::new("lan-scan", tr!("相机扫码"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|v, _, w, cx| v.lan_scan(w, cx))),
                );
                let body = body.child(sources);
                actions = actions.child(
                    Button::new("lan-review", tr!("核对文件"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .state(ButtonState::disabled_if(
                            busy || panel.input.read(cx).value().trim().is_empty(),
                        ))
                        .on_click(cx.listener(move |v, _, window, cx| {
                            if let Some(p) = &v.detail.lan {
                                let code = p.input.read(cx).value().trim().to_owned();
                                if p.new_instance {
                                    v.inspect_lan_import(code, cx);
                                } else if let Some(id) = id {
                                    v.lan_job(id, Job::Review(code), window, cx);
                                }
                            }
                        })),
                );
                body
            }
            Phase::Busy(text, total) => {
                let received = panel.activity.bytes();
                let fraction = (*total > 0).then(|| received as f32 / *total as f32);
                let meter = bamboo_ui_downloads::task_progress(
                    "lan-progress",
                    *text,
                    fraction,
                    true,
                    window,
                    cx,
                );
                body.child(TEXT_ACTION.label(div(), *text))
                    .child(meter)
                    .when(panel.dav.is_some() && received > 0, |body| {
                        body.child(TEXT_CAPTION.apply(muted(size(received), cx)))
                    })
                    .when(*total > 0, |body| {
                        let label = format!("{} / {}", size(received), size(*total));
                        body.child(TEXT_CAPTION.apply(muted(label, cx)))
                    })
            }
            Phase::Error(e) => body.child(status(e.clone(), StatusTone::Danger, cx)),
            Phase::Done(message) => body.child(status(message.clone(), StatusTone::Success, cx)),
            Phase::Installing(install) => install.render(body, window, cx),
            Phase::New(new, page) => {
                let body = create::summary(body, new.profile(), cx);
                let (review, confirm) = self.lan_review(body, None, busy, new.review(), *page, cx);
                actions = actions.child(confirm);
                review
            }
            Phase::Review(r, page) => {
                let (review, confirm) = self.lan_review(body, id, busy, r, *page, cx);
                actions = actions.child(confirm);
                review
            }
        };
        ToolPanel::new(body).footer(actions)
    }
}

impl AppShell {
    fn lan_review(
        &self,
        mut body: Div,
        id: Option<ItemId>,
        busy: bool,
        r: &lan::Review,
        page: usize,
        cx: &Context<Self>,
    ) -> (Div, Button) {
        body = body.child(TEXT_SETTINGS_SUPPORTING.apply(muted(
            tr!("模组可以运行代码。仅接收来自可信设备的文件。"),
            cx,
        )));
        let summary = Section::on(palette(cx).inset_surface())
            .child(SettingRow::control(
                tr!("需要传输"),
                "",
                SettingRow::value(size(r.network), cx),
                cx,
            ))
            .child(SettingRow::control(
                tr!("断点复用"),
                "",
                SettingRow::value(size(r.resumed), cx),
                cx,
            ))
            .build();
        body = body
            .child(summary)
            .child(TEXT_SETTINGS_SUPPORTING.apply(muted(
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

        let mut files = Section::on(palette(cx).inset_surface());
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
            files = files.child(SettingRow::entry(action, name, cx));
        }

        if !files.is_empty() {
            body = body.child(files.build());
        }
        if pages > 1 {
            let pager = Pagination::new(page, pages);
            body = body.child(
                pager.simple("lan-review-pages", false, cx, |view, next, _, cx| {
                    if let Some(Panel {
                        phase: Phase::Review(_, page) | Phase::New(_, page),
                        ..
                    }) = &mut view.detail.lan
                    {
                        *page = next;
                        reset_scroll(&view.detail.lan_scroll);
                        cx.notify();
                    }
                }),
            );
        }

        let confirm = Button::new(
            "lan-confirm",
            if id.is_none() {
                tr!("新建并接收")
            } else if r.files.is_empty() {
                tr!("完成核对")
            } else {
                tr!("确认接收")
            },
        )
        .tile()
        .variant(ButtonVariant::Primary)
        .state(ButtonState::disabled_if(busy))
        .on_click(cx.listener(move |v, _, window, cx| {
            let Some(id) = id else {
                v.install_lan_import(window, cx);
                return;
            };
            if v.instance_busy(id) {
                return;
            }

            if let Some(p) = &mut v.detail.lan
                && matches!(p.phase, Phase::Review(..))
                && let Phase::Review(r, _) = std::mem::replace(&mut p.phase, Phase::Code)
            {
                v.lan_job(id, Job::Receive(r), window, cx);
            }
        }));
        (body, confirm)
    }
}
