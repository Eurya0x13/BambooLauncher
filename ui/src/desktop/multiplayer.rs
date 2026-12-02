use std::{collections::HashMap, fs::File, io::BufReader, path::Path};

use gpui_kit::component::select::SelectEvent;
use gpui_kit::{
    ClipboardItem, Context, Entity, ParentElement as _, Styled as _, Window, div, transparent_black,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, InputState, SelectFieldState, StatusTone,
        new_select, select_field_on, status, text_field_on, tokens::*,
    },
    minecraft::multiplayer::{self, ServerAddress, ServerStatus},
};

use super::{
    app_shell::AppShell,
    model::ItemId,
    page_scaffold::PageScaffold,
    store,
    widgets::{column, input, muted, row},
};

#[cfg(target_os = "linux")]
mod rooms;

#[derive(Clone, Deserialize, Serialize)]
struct SavedServer {
    id: Uuid,
    name: String,
    address: ServerAddress,
}

enum Ping {
    Checking,
    Online(ServerStatus),
    Unreachable,
}

pub(super) struct Multiplayer {
    instance: Entity<SelectFieldState<Option<ItemId>>>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    servers: Vec<SavedServer>,
    pings: HashMap<Uuid, Ping>,
    read_error: Option<String>,
    #[cfg(target_os = "linux")]
    room: rooms::RoomPage,
}

impl Multiplayer {
    #[cfg(target_os = "linux")]
    pub(super) fn stop_on_quit(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.room.stop_on_quit()
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let instance = new_select(Vec::new(), None, window, cx);
        cx.subscribe_in(&instance, window, |view, _, event, _, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                view.load_servers(cx);
            }
        })
        .detach();
        Self {
            instance,
            name: input("服务器名称", window, cx, |_, _| {}),
            address: input("例如 play.example.org:25565", window, cx, |_, _| {}),
            servers: Vec::new(),
            pings: HashMap::new(),
            read_error: None,
            #[cfg(target_os = "linux")]
            room: rooms::RoomPage::new(window, cx),
        }
    }
}

fn read(directory: &Path) -> anyhow::Result<Vec<SavedServer>> {
    match File::open(directory.join("bamboo-servers.json")) {
        Ok(file) => Ok(serde_json::from_reader(BufReader::new(file))?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

impl AppShell {
    fn multiplayer_instance(&self, cx: &Context<Self>) -> Option<ItemId> {
        self.multiplayer
            .instance
            .read(cx)
            .selected_value()
            .copied()
            .flatten()
    }

    pub(super) fn prepare_multiplayer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.multiplayer_instance(cx);
        let instances: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|instance| instance.directory.is_some())
            .collect();
        let target = selected
            .filter(|id| instances.iter().any(|item| item.id == *id))
            .or_else(|| {
                self.library
                    .home
                    .filter(|id| instances.iter().any(|item| item.id == *id))
            })
            .or_else(|| instances.first().map(|item| item.id));
        let choices = instances
            .into_iter()
            .map(|item| Choice::new(Some(item.id), item.name.clone()))
            .collect();
        self.multiplayer.instance.update(cx, |select, cx| {
            select.set_items(choices, window, cx);
            select.set_selected_value(&target, window, cx);
        });
        self.load_servers(cx);
    }

    fn load_servers(&mut self, cx: &mut Context<Self>) {
        let result = self
            .multiplayer_instance(cx)
            .and_then(|id| self.library.instance(id))
            .and_then(|instance| instance.directory.as_deref())
            .map(read)
            .transpose();
        self.multiplayer.read_error = result.as_ref().err().map(|error| format!("{error:#}"));
        self.multiplayer.servers = result.ok().flatten().unwrap_or_default();
        self.multiplayer.pings.clear();
        cx.notify();
    }

    fn change_servers(
        &mut self,
        change: impl FnOnce(&mut Vec<SavedServer>) -> anyhow::Result<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = (|| {
            let id = self
                .multiplayer_instance(cx)
                .ok_or_else(|| anyhow::anyhow!(tr!("请选择目标实例")))?;
            let path = self
                .library
                .instance(id)
                .and_then(|item| item.directory.as_deref())
                .ok_or_else(|| anyhow::anyhow!(tr!("实例还未安装完成")))?;
            let _lock = store::lock(&path.join("bamboo-servers.lock"))?;
            let mut changed = read(path)?;
            change(&mut changed)?;
            store::write(&path.join("bamboo-servers.json"), &changed)?;
            Ok::<_, anyhow::Error>(changed)
        })();
        match result {
            Ok(changed) => {
                self.multiplayer
                    .pings
                    .retain(|id, _| changed.iter().any(|server| server.id == *id));
                self.multiplayer.servers = changed;
                self.multiplayer.read_error = None;
                cx.notify();
                true
            }
            Err(error) => {
                self.notify_error(format!("{} - {error:#}", tr!("保存服务器列表失败")), cx);
                false
            }
        }
    }

    fn add_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = match self
            .multiplayer
            .address
            .read(cx)
            .value()
            .parse::<ServerAddress>()
        {
            Ok(address) => address,
            Err(_) => {
                self.notify_warning(tr!("请输入有效的服务器地址"), cx);
                return;
            }
        };
        let name = self.multiplayer.name.read(cx).value().trim().to_owned();
        let name = if name.is_empty() {
            address.to_string()
        } else {
            name
        };
        if name.chars().count() > 96 || name.chars().any(char::is_control) {
            self.notify_warning(tr!("服务器名称无效"), cx);
            return;
        }
        if self.change_servers(
            |servers| {
                anyhow::ensure!(servers.len() < 256, tr!("服务器列表已满"));
                anyhow::ensure!(
                    servers.iter().all(|server| server.address != address),
                    tr!("服务器已在列表中")
                );
                servers.push(SavedServer {
                    id: Uuid::new_v4(),
                    name,
                    address,
                });
                Ok(())
            },
            cx,
        ) {
            self.multiplayer
                .name
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.multiplayer
                .address
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn ping_server(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(server) = self
            .multiplayer
            .servers
            .iter()
            .find(|server| server.id == id)
        else {
            return;
        };
        if matches!(self.multiplayer.pings.get(&id), Some(Ping::Checking)) {
            return;
        }
        let address = server.address.clone();
        let instance = self.multiplayer_instance(cx);
        self.multiplayer.pings.insert(id, Ping::Checking);
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    multiplayer::status(&address).map_or(Ping::Unreachable, Ping::Online)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.multiplayer_instance(cx) == instance
                    && matches!(view.multiplayer.pings.get(&id), Some(Ping::Checking))
                {
                    view.multiplayer.pings.insert(id, result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn multiplayer_page(&self, cx: &Context<Self>) -> PageScaffold {
        let selected = self.multiplayer_instance(cx);
        let ready = selected.is_some() && self.multiplayer.read_error.is_none();
        let mut content = column().w_full().gap(SPACE_S4).child(
            self.workspace_panel(cx)
                .w_full()
                .child(TEXT_H3.apply(div().child(tr!("实例服务器"))))
                .child(select_field_on(
                    "multiplayer-instance",
                    tr!("目标实例"),
                    tr!("选择目标实例"),
                    &self.multiplayer.instance,
                    transparent_black(),
                    cx,
                ))
                .children(
                    (selected.is_none())
                        .then(|| muted(tr!("安装实例后即可保存和直连服务器。"), cx)),
                )
                .children(self.multiplayer.read_error.as_ref().map(|error| {
                    status(
                        format!("{} - {error}", tr!("读取服务器列表失败")),
                        StatusTone::Danger,
                        cx,
                    )
                }))
                .children(ready.then(|| {
                    column()
                        .child(text_field_on(
                            "server-name",
                            tr!("服务器名称"),
                            &self.multiplayer.name,
                            None,
                            transparent_black(),
                            cx,
                        ))
                        .child(text_field_on(
                            "server-address",
                            tr!("服务器地址"),
                            &self.multiplayer.address,
                            None,
                            transparent_black(),
                            cx,
                        ))
                        .child(
                            Button::new("server-add", tr!("添加服务器"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(
                                    cx.listener(|view, _, window, cx| view.add_server(window, cx)),
                                ),
                        )
                }))
                .children(self.multiplayer.servers.iter().map(|server| {
                    let id = server.id;
                    let address = server.address.clone();
                    let copy = address.to_string();
                    let ping = match self.multiplayer.pings.get(&id) {
                        Some(Ping::Online(server_status)) => status(
                            format!(
                                "{} - {}/{} - {} ms",
                                server_status.version.name,
                                server_status.players.online,
                                server_status.players.max,
                                server_status.latency.as_millis(),
                            ),
                            StatusTone::Success,
                            cx,
                        ),
                        Some(Ping::Checking) => {
                            status(tr!("正在检查服务器"), StatusTone::Active, cx)
                        }
                        Some(Ping::Unreachable) => {
                            status(tr!("服务器未响应"), StatusTone::Warning, cx)
                        }
                        None => muted(address.to_string(), cx),
                    };
                    column()
                        .w_full()
                        .gap(SPACE_S2)
                        .child(TEXT_BODY.apply(div().child(server.name.clone())))
                        .child(ping)
                        .child(
                            row()
                                .flex_wrap()
                                .child(
                                    Button::new(format!("server-connect-{id}"), tr!("启动并连接"))
                                        .tile()
                                        .variant(ButtonVariant::Primary)
                                        .state(ButtonState::disabled_if(
                                            selected.is_none_or(|id| self.launch_blocked(id)),
                                        ))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            if let Some(current) = selected {
                                                view.launch_with_server(
                                                    current,
                                                    Some(address.clone()),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        })),
                                )
                                .child(
                                    Button::new(format!("server-ping-{id}"), tr!("检查状态"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .state(ButtonState::disabled_if(matches!(
                                            self.multiplayer.pings.get(&id),
                                            Some(Ping::Checking)
                                        )))
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.ping_server(id, cx)
                                        })),
                                )
                                .child(
                                    Button::new(format!("server-copy-{id}"), tr!("复制地址"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy.clone(),
                                            ))
                                        }),
                                )
                                .child(
                                    Button::new(format!("server-remove-{id}"), tr!("移除"))
                                        .tile()
                                        .variant(ButtonVariant::DangerOutline)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.change_servers(
                                                |servers| {
                                                    servers.retain(|server| server.id != id);
                                                    Ok(())
                                                },
                                                cx,
                                            );
                                        })),
                                ),
                        )
                })),
        );
        #[cfg(target_os = "linux")]
        {
            content = content.child(self.room_panel(cx));
        }
        #[cfg(not(target_os = "linux"))]
        {
            content = content.child(muted(
                tr!("陶瓦联机房间目前支持 Linux x86_64 和 ARM64。"),
                cx,
            ));
        }
        PageScaffold::new("multiplayer", tr!("多人联机"), DESKTOP_MAIN_PADDING).body(content)
    }
}
