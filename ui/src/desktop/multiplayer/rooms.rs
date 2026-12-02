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
    app_shell::AppShell,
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
            code: input("输入陶瓦房间码", window, cx, |_, _| {}),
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
    fn start_room(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.multiplayer.room.stop.is_some() {
            return;
        }
        let Some(account) = self.library.selected_account() else {
            self.notify_warning(tr!("请先选择用于联机的账户"), cx);
            return;
        };
        let player = account.name.clone();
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
        cx.spawn(async move |view, cx| {
            loop {
                match updates.try_recv() {
                    Ok(Ok(state)) => {
                        if view
                            .update(cx, |view, cx| {
                                view.multiplayer.room.state = Some(state);
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Ok(Err(error)) => {
                        let _ = view.update(cx, |view, cx| {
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
                        let _ = view.update(cx, |view, cx| {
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

    pub(super) fn room_panel(&self, cx: &Context<Self>) -> Div {
        let room = &self.multiplayer.room;
        let title = TEXT_H3.apply(div().child(tr!("陶瓦联机")));
        let credit = Button::new(
            "terracotta-project",
            "Terracotta - © burningtnt - AGPL-3.0-or-later",
        )
        .tile()
        .variant(ButtonVariant::Ghost)
        .on_click(|_, _, cx| cx.open_url("https://github.com/burningtnt/Terracotta"));
        let mut card = self
            .workspace_panel(cx)
            .w_full()
            .child(title)
            .child(row().child(credit));
        if !terracotta::supported() {
            return card.child(muted(
                tr!("陶瓦联机房间目前支持 Linux x86_64 和 ARM64。"),
                cx,
            ));
        }

        if let Some(error) = &room.error {
            card = card.child(status(
                format!("{} - {error}", tr!("陶瓦联机失败")),
                StatusTone::Danger,
                cx,
            ));
        }
        if room.stop.is_none() {
            return card
                .child(muted(
                    tr!("建房后，请在房主的游戏内选择「对局域网开放」。"),
                    cx,
                ))
                .child(text_field_on(
                    "terracotta-code",
                    tr!("房间码"),
                    &room.code,
                    None,
                    transparent_black(),
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .child(
                            Button::new("terracotta-host", tr!("创建房间"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.start_room(Mode::Host, cx)),
                                ),
                        )
                        .child(
                            Button::new("terracotta-join", tr!("加入房间"))
                                .tile()
                                .variant(ButtonVariant::Primary)
                                .state(ButtonState::disabled_if(
                                    room.code.read(cx).value().trim().is_empty(),
                                ))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    match Mode::join(
                                        view.multiplayer.room.code.read(cx).value().as_ref(),
                                    ) {
                                        Ok(mode) => view.start_room(mode, cx),
                                        Err(_) => {
                                            view.notify_warning(tr!("请输入有效的陶瓦房间码"), cx)
                                        }
                                    }
                                })),
                        ),
                );
        }

        let status = if room.leaving {
            tr!("正在关闭房间")
        } else {
            match &room.state {
                None | Some(RoomState::Waiting) => tr!("正在准备陶瓦联机组件"),
                Some(RoomState::HostScanning) => tr!("等待房主将游戏对局域网开放"),
                Some(RoomState::HostStarting { .. }) => tr!("正在创建房间"),
                Some(RoomState::GuestConnecting | RoomState::GuestStarting) => tr!("正在连接房间"),
                Some(RoomState::HostOk { .. } | RoomState::GuestOk { .. }) => tr!("联机房间已就绪"),
                Some(RoomState::Exception { .. }) => tr!("房间连接失败，请退出后重试。"),
            }
        };
        card = card.child(TEXT_BODY.apply(div().child(status)));
        if !room.leaving {
            match &room.state {
                Some(RoomState::HostOk { room, profiles }) => {
                    card = card
                        .child(TEXT_MONO.apply(div().child(room.clone())))
                        .child(copy_button("copy-room", tr!("复制房间码"), room.clone()))
                        .child(column().children(
                            profiles.iter().map(|member| muted(member.name.clone(), cx)),
                        ));
                }
                Some(RoomState::GuestOk { url, profiles }) => {
                    let selected = self.multiplayer_instance(cx);
                    let url = url.clone();
                    card = card
                        .child(TEXT_MONO.apply(div().child(url.to_string())))
                        .child(
                            row()
                                .flex_wrap()
                                .child(copy_button(
                                    "copy-room-address",
                                    tr!("复制地址"),
                                    url.to_string(),
                                ))
                                .child(
                                    Button::new("launch-room", tr!("启动并连接"))
                                        .tile()
                                        .variant(ButtonVariant::Primary)
                                        .state(ButtonState::disabled_if(
                                            selected.is_none_or(|id| self.launch_blocked(id)),
                                        ))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            if let Some(id) = selected {
                                                view.launch_with_server(
                                                    id,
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

        card.child(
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
        )
    }
}

fn copy_button(id: &'static str, label: &'static str, value: String) -> Button {
    Button::new(id, label)
        .tile()
        .variant(ButtonVariant::Outline)
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.clone())))
}
