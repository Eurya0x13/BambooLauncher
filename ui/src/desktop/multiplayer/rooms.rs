use std::{
    sync::mpsc::{self, Sender, TryRecvError},
    thread::JoinHandle,
    time::Duration,
};

use gpui_kit::{
    ClipboardItem, Context, Div, Entity, ParentElement as _, Styled as _, Window, div,
    transparent_black,
};

use super::super::{
    app_shell::{AppShell, Route},
    model::ItemId,
    widgets::{column, input, muted, row},
};
use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, InputState, StatusTone, status, text_field_on,
        tokens::*,
    },
    minecraft::{
        self,
        multiplayer::terracotta::{self, Mode, Room, RoomState},
    },
};

pub(super) struct RoomPage {
    code: Entity<InputState>,
    stop: Option<Sender<()>>,
    worker: Option<JoinHandle<()>>,
    leaving: bool,
    state: Option<RoomState>,
    error: Option<String>,
}

impl RoomPage {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        Self {
            code: input("粘贴房间邀请或陶瓦房间码", window, cx, |_, _| {}),
            stop: None,
            worker: None,
            leaving: false,
            state: None,
            error: None,
        }
    }

    pub(super) fn stop_on_quit(&mut self) -> Option<JoinHandle<()>> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }

        self.worker.take()
    }
}

impl AppShell {
    pub(in crate::desktop) fn forwarding_room(&self) -> bool {
        self.multiplayer.room.stop.is_some() || self.multiplayer.room.worker.is_some()
    }

    fn start_room(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiplayer.room.stop.is_some() {
            return;
        }

        let Some(account) = self.library.selected_account() else {
            self.notify_warning(tr!("请先选择用于联机的账户"), cx);
            return;
        };

        let player = account.name.clone();
        let host_account = account.uuid;
        let mut host_instance = match mode {
            Mode::Host => self.multiplayer_instance(cx),
            Mode::Guest(_) => None,
        };
        let (stop, stopped) = mpsc::channel();
        let (send, updates) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("bamboo-terracotta".into())
            .spawn(move || {
                let run = || -> anyhow::Result<()> {
                    let cache = minecraft::private_data_dir()?.join("multiplayer");
                    let mut room = Room::start(&cache, mode, &player)?;
                    let mut previous = None;

                    loop {
                        if !matches!(stopped.try_recv(), Err(TryRecvError::Empty)) {
                            return Ok(());
                        }

                        let state = room.state()?;
                        if previous.as_ref() != Some(&state) {
                            if send.send(Ok(state.clone())).is_err() {
                                return Ok(());
                            }

                            previous = Some(state);
                        }

                        if !matches!(
                            stopped.recv_timeout(Duration::from_millis(650)),
                            Err(mpsc::RecvTimeoutError::Timeout)
                        ) {
                            return Ok(());
                        }
                    }
                };

                if let Err(error) = run() {
                    let _ = send.send(Err(format!("{error:#}")));
                }
            });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                self.notify_error(format!("{} - {error}", tr!("启动陶瓦联机失败")), cx);
                return;
            }
        };
        let room = &mut self.multiplayer.room;

        room.stop = Some(stop);
        room.worker = Some(worker);
        room.state = None;
        room.error = None;
        cx.spawn_in(window, async move |view, cx| {
            loop {
                match updates.try_recv() {
                    Ok(Ok(state)) => {
                        if view
                            .update_in(cx, |view, window, cx| {
                                // A host needs a running game to open to LAN before HostOk.
                                let active_host = matches!(
                                    state,
                                    RoomState::HostScanning
                                        | RoomState::HostStarting { .. }
                                        | RoomState::HostOk { .. }
                                );
                                let room = &mut view.multiplayer.room;
                                room.state = Some(state);

                                if active_host
                                    && !room.leaving
                                    && room.stop.is_some()
                                    && let Some(id) = host_instance.take()
                                {
                                    view.launch_room_host(id, host_account, window, cx);
                                }

                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Ok(Err(error)) => {
                        let _ = view.update_in(cx, |view, _, cx| {
                            view.multiplayer.room.error = Some(error);
                            cx.notify();
                        });
                    }
                    Err(TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(180))
                            .await;
                    }
                    Err(TryRecvError::Disconnected) => {
                        let _ = view.update_in(cx, |view, _, cx| {
                            let room = &mut view.multiplayer.room;
                            room.stop = None;
                            room.worker = None;
                            room.leaving = false;
                            room.state = None;
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn launch_room_host(
        &mut self,
        id: ItemId,
        account: uuid::Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.game_launch.uses(id, None) {
            return;
        }

        if self
            .library
            .instance(id)
            .and_then(|instance| instance.content_directory())
            .is_none()
            || self.launch_blocked(id)
        {
            self.notify_warning(
                tr!("目标实例暂时无法启动。房间将继续等待游戏对局域网开放。"),
                cx,
            );
            return;
        }

        if self
            .library
            .selected_account()
            .is_none_or(|current| current.uuid != account)
        {
            self.notify_warning(tr!("联机账户已切换，请手动启动游戏。"), cx);
            return;
        }

        self.launch_from(id, Route::Multiplayer, None, window, cx);
    }

    pub(super) fn room_panel(&self, cx: &Context<Self>) -> Div {
        let room = &self.multiplayer.room;
        let credit = Button::new(
            "terracotta-project",
            "Terracotta - © burningtnt - AGPL-3.0-or-later",
        )
        .tile()
        .variant(ButtonVariant::Ghost)
        .on_click(|_, _, cx| cx.open_url("https://github.com/burningtnt/Terracotta"));
        let mut content = column().w_full();

        if !terracotta::supported() {
            return content
                .child(
                    self.workspace_panel(cx)
                        .child(muted(tr!("此平台暂无可用的陶瓦联机组件。"), cx)),
                )
                .child(row().child(credit));
        }

        if let Some(error) = &room.error {
            content = content.child(status(
                format!("{} - {error}", tr!("陶瓦联机失败")),
                StatusTone::Danger,
                cx,
            ));
        }

        if room.stop.is_none() {
            let tile = || {
                self.detail_tile(cfg!(target_os = "android"), cx)
                    .gap(SPACE_S3)
                    .flex_grow(1.)
                    .flex_basis(ui_length(DESKTOP_INSPECTOR_WIDTH))
                    .justify_between()
            };
            let selected = self.multiplayer_instance(cx);
            let host = tile()
                .child(self.detail_section("01", tr!("邀请朋友"), cx))
                .child(muted(
                    match selected {
                        Some(id) if self.game_launch.uses(id, None) => {
                            tr!("进入世界后，请选择「对局域网开放」。")
                        }
                        Some(_) => {
                            tr!("建房后自动启动所选实例。进入世界后，请选择「对局域网开放」。")
                        }
                        None => tr!("可为已打开的游戏建房。进入世界后，请选择「对局域网开放」。"),
                    },
                    cx,
                ))
                .child(
                    row().child(
                        Button::new("terracotta-host", tr!("创建房间"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.start_room(Mode::Host, window, cx)
                            })),
                    ),
                );
            let join = tile()
                .child(self.detail_section("02", tr!("加入朋友的房间"), cx))
                .child(text_field_on(
                    "terracotta-code",
                    tr!("房间邀请或房间码"),
                    &room.code,
                    None,
                    transparent_black(),
                    cx,
                ))
                .child(
                    row().child(
                        Button::new("terracotta-join", tr!("加入房间"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(
                                room.code.read(cx).value().trim().is_empty(),
                            ))
                            .on_click(cx.listener(|view, _, window, cx| {
                                match Mode::join(
                                    view.multiplayer.room.code.read(cx).value().as_ref(),
                                ) {
                                    Ok(mode) => view.start_room(mode, window, cx),
                                    Err(_) => {
                                        view.notify_warning(tr!("请输入有效的陶瓦房间码或邀请"), cx)
                                    }
                                }
                            })),
                    ),
                );

            return content
                .child(
                    row()
                        .gap(SPACE_S4)
                        .items_stretch()
                        .flex_wrap()
                        .child(host)
                        .child(join),
                )
                .child(row().child(credit));
        }

        let mut card =
            self.workspace_panel(cx)
                .w_full()
                .child(self.detail_section("01", tr!("当前房间"), cx));

        let status = if room.leaving {
            tr!("正在关闭房间")
        } else {
            match &room.state {
                None | Some(RoomState::Waiting) => tr!("正在准备陶瓦联机组件"),
                Some(RoomState::HostScanning) => tr!("等待房主将游戏对局域网开放"),
                Some(RoomState::HostStarting { .. }) => tr!("正在创建房间"),
                Some(RoomState::GuestConnecting | RoomState::GuestStarting) => tr!("正在连接房间"),
                Some(RoomState::HostOk {
                    invitation: None, ..
                }) => tr!("正在连接公共节点，连通后可复制邀请。"),
                Some(RoomState::HostOk { .. } | RoomState::GuestOk { .. }) => tr!("联机房间已就绪"),
                Some(RoomState::Exception { kind }) => match kind {
                    0 => tr!("未能连接到房主，请确认房间仍开放且双方网络可用。"),
                    1 => tr!("与房主的连接已中断。"),
                    2 => tr!("访客端的联机服务已停止。"),
                    3 => tr!("房主端的联机服务已停止。"),
                    4 => tr!("游戏已停止响应，请确认世界仍对局域网开放。"),
                    5 => tr!("房主返回的联机协议响应无效。"),
                    _ => tr!("房间连接失败，请退出后重试。"),
                },
            }
        };

        card = card.child(TEXT_BODY.apply(div().child(status)));

        if !room.leaving {
            match &room.state {
                Some(RoomState::HostOk {
                    room,
                    profiles,
                    invitation,
                }) => {
                    card = card
                        .child(
                            row()
                                .flex_wrap()
                                .child(TEXT_MONO.apply(div().child(room.clone())))
                                .child(
                                    copy_button(
                                        "copy-invitation",
                                        tr!("复制邀请"),
                                        invitation.clone().unwrap_or_default(),
                                    )
                                    .state(ButtonState::disabled_if(invitation.is_none())),
                                )
                                .child(copy_button("copy-room", tr!("复制房间码"), room.clone())),
                        )
                        .child(column().children(
                            profiles.iter().map(|member| muted(member.name.clone(), cx)),
                        ));
                }
                Some(RoomState::GuestOk { url, profiles }) => {
                    let selected = self.multiplayer_instance(cx);
                    let url = url.clone();
                    card = card
                        .child(
                            row()
                                .flex_wrap()
                                .child(TEXT_MONO.apply(div().child(url.to_string())))
                                .child(copy_button(
                                    "copy-room-address",
                                    tr!("复制地址"),
                                    url.to_string(),
                                )),
                        )
                        .child(
                            row().child(
                                Button::new("launch-room", tr!("启动并连接"))
                                    .tile()
                                    .variant(ButtonVariant::Primary)
                                    .state(ButtonState::disabled_if(
                                        selected.is_none_or(|id| self.launch_blocked(id)),
                                    ))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        if let Some(id) = selected {
                                            view.launch_from(
                                                id,
                                                Route::Multiplayer,
                                                Some(url.clone()),
                                                window,
                                                cx,
                                            );
                                        }
                                    })),
                            ),
                        )
                        .child(column().children(
                            profiles.iter().map(|member| muted(member.name.clone(), cx)),
                        ));
                }
                _ => {}
            }
        }

        card = card.child(
            row().child(
                Button::new("leave-terracotta", tr!("关闭联机"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(room.leaving))
                    .on_click(cx.listener(|view, _, _, cx| {
                        let room = &mut view.multiplayer.room;
                        if let Some(stop) = room.stop.as_ref() {
                            let _ = stop.send(());
                            room.leaving = true;
                            cx.notify();
                        }
                    })),
            ),
        );

        content.child(card).child(row().child(credit))
    }
}

fn copy_button(id: &'static str, label: &'static str, value: String) -> Button {
    Button::new(id, label)
        .tile()
        .variant(ButtonVariant::Outline)
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.clone())))
}
