use std::{
    sync::mpsc::{self, TryRecvError},
    time::Duration,
};

use super::super::{
    app_shell::{AppShell, Route},
    model::ItemId,
};
use crate::minecraft::{
    self,
    multiplayer::terracotta::{Mode, Room, RoomState},
};
use gpui_kit::{Context, Window};

impl AppShell {
    pub(in crate::desktop) fn forwarding_room(&self) -> bool {
        self.multiplayer.room.stop.is_some() || self.multiplayer.room.worker.is_some()
    }

    pub(super) fn start_room(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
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
}
