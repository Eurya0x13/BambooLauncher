#[macro_use]
extern crate bamboo_i18n;

use bamboo_design::design_system::{InputState, SelectFieldState};
use bamboo_multiplayer::multiplayer::{ServerAddress, ServerStatus, terracotta::RoomState};
use bamboo_ui_types::ItemId;
use bamboo_ui_widgets::input;
use gpui_kit::{Context, Entity, FocusHandle, ScrollHandle, Window};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::mpsc::Sender, thread::JoinHandle};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
pub struct SavedServer {
    pub id: Uuid,
    pub name: String,
    pub address: ServerAddress,
}

pub enum Ping {
    Checking,
    Online(ServerStatus),
    Unreachable,
}

pub struct Multiplayer {
    pub scroll: ScrollHandle,
    pub adding_to: Option<ItemId>,
    pub add_focus: FocusHandle,
    pub instance: Entity<SelectFieldState<Option<ItemId>>>,
    pub name: Entity<InputState>,
    pub address: Entity<InputState>,
    pub servers: Vec<SavedServer>,
    pub pings: HashMap<Uuid, Ping>,
    pub read_error: Option<String>,
    pub room: RoomPage,
}

impl Multiplayer {
    pub fn stop_on_quit(&mut self) -> Option<JoinHandle<()>> {
        self.room.stop_on_quit()
    }
}

pub struct RoomPage {
    pub code: Entity<InputState>,
    pub stop: Option<Sender<()>>,
    pub worker: Option<JoinHandle<()>>,
    pub leaving: bool,
    pub state: Option<RoomState>,
    pub error: Option<String>,
}

impl RoomPage {
    pub fn new<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Self {
        Self {
            code: input("粘贴房间邀请或陶瓦房间码", window, cx, |_, _| {}),
            stop: None,
            worker: None,
            leaving: false,
            state: None,
            error: None,
        }
    }

    pub fn status(&self) -> &'static str {
        if self.leaving {
            tr!("正在关闭房间")
        } else {
            match &self.state {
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
        }
    }

    pub fn stop_on_quit(&mut self) -> Option<JoinHandle<()>> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }

        self.worker.take()
    }
}
