//! Friends gather below the gate. Rooms are on the left, servers on the right.
use super::*;
use crate::design_system::{
    Button, ButtonState, ButtonVariant, Continuous as _, ControlSize, Curve, IconName, StatusTone,
    palette, search_field_on, sized_icon, status, text_field_on, tokens::*,
};
use crate::desktop::staging::{
    BOTTOM, TOP, field_face, filter_menu, stage_action, stage_button, stage_panel, units,
};
use crate::desktop::{
    home::Wings,
    model::{Account, AccountKind},
    widgets::{column, menu, muted, row},
};
use crate::minecraft::account::{OfflineProfile, head::default_skin, skin};
use crate::minecraft::multiplayer::terracotta::{self, RoomState};
use bamboo_ui_home::layout::Layout;
use bamboo_ui_multiplayer::Character;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Div, FontWeight, Hsla, InteractiveElement as _, MouseButton,
    ParentElement as _, RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _,
    div, hsla, img, px,
};
use std::sync::Arc;

enum InstancePicker {
    Room,
    Server,
}

const PAD: f32 = 22.;
const FIGURE: f32 = 330.;
/// Sideways and upward steps, in figure heights. The first player stands in front.
const SPOTS: [(f32, f32, f32); 5] = [
    (0., 0., -0.35),
    (-0.36, 0.2, -0.7),
    (0.36, 0.2, 0.45),
    (-0.17, 0.46, -0.5),
    (0.19, 0.46, 0.3),
];

fn character(
    account: Option<(uuid::Uuid, AccountKind)>,
    name: &str,
    yaw: f32,
) -> Option<Character> {
    let own = account.and_then(|(uuid, kind)| match kind {
        AccountKind::Offline => skin::offline_profile(uuid).ok()?.skin,
        AccountKind::Microsoft => skin::cached_wardrobe(uuid)?.cached_skin(),
        AccountKind::External => None,
    });
    let id = match account {
        Some((uuid, _)) => uuid,
        None => OfflineProfile::new(name).ok()?.uuid,
    };
    let skin = own.or_else(|| default_skin(id).ok())?;
    let atlas = skin.rgba().ok()?;
    let body = bamboo_ui_player::model::figure(&atlas, skin.model, yaw);
    let render = |pixels| Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));

    Some(Character {
        body: render(body),
        face: render(face(&atlas)),
    })
}

/// The front of the head with its outer layer, enlarged with hard edges.
fn face(atlas: &image::RgbaImage) -> image::RgbaImage {
    image::RgbaImage::from_fn(64, 64, |x, y| {
        let (x, y) = (x / 8, y / 8);
        let hat = *atlas.get_pixel(40 + x, 8 + y);
        let mut pixel = if hat[3] > 127 {
            hat
        } else {
            *atlas.get_pixel(8 + x, 8 + y)
        };
        pixel[3] = 255;

        // GPUI uploads BGRA pixels.
        pixel.0.swap(0, 2);
        pixel
    })
}

/// A steady color for each address, so a list is easier to scan.
fn server_color(address: &str) -> Hsla {
    const HUES: [f32; 6] = [0.43, 0.59, 0.74, 0.08, 0.93, 0.52];
    let sum = address.bytes().fold(7_u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(u32::from(byte))
    });

    hsla(HUES[sum as usize % HUES.len()], 0.42, 0.46, 1.)
}

fn heading(title: &'static str) -> Div {
    div()
        .text_size(units(20.))
        .line_height(units(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

impl AppShell {
    fn company(&self) -> Vec<String> {
        let profiles = match &self.multiplayer.room.state {
            Some(RoomState::HostOk { profiles, .. } | RoomState::GuestOk { profiles, .. }) => {
                profiles.as_slice()
            }
            _ => &[],
        };
        let own = self
            .library
            .selected_account()
            .map(|account| account.name.clone());
        let mut names: Vec<_> = own.iter().cloned().collect();
        for member in profiles {
            if !names.contains(&member.name) {
                names.push(member.name.clone());
            }
        }

        names
    }

    /// Draw missing characters and check servers that were never checked.
    pub(in crate::desktop) fn sync_company(&mut self, cx: &mut Context<Self>) {
        if self.route != Route::Multiplayer {
            return;
        }

        for (index, name) in self.company().into_iter().enumerate() {
            if self.multiplayer.figures.contains_key(&name) {
                continue;
            }

            let own = |account: &&Account| account.name == name;
            let account = self
                .library
                .selected_account()
                .filter(own)
                .map(|account| (account.uuid, account.kind));
            let yaw = SPOTS[index % SPOTS.len()].2;
            self.multiplayer.figures.insert(name.clone(), None);
            cx.spawn(async move |view, cx| {
                let key = name.clone();
                let image = cx
                    .background_executor()
                    .spawn(async move { character(account, &name, yaw) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    view.multiplayer.figures.insert(key, image);
                    cx.notify();
                });
            })
            .detach();
        }

        let unknown: Vec<_> = self
            .multiplayer
            .servers
            .iter()
            .map(|server| server.id)
            .filter(|id| !self.multiplayer.pings.contains_key(id))
            .collect();
        for id in unknown {
            self.ping_server(id, cx);
        }
    }

    pub(in crate::desktop) fn multiplayer_stage(
        &self,
        wings: Wings,
        chrome: Layout,
        cx: &Context<Self>,
    ) -> Div {
        let room = (chrome.height - chrome.header) / wings.scale - TOP - BOTTOM;
        let alone = self.multiplayer.room.stop.is_none() && terracotta::supported();
        // Panels end with their content, so the scene fills what is left.
        let rooms = column()
            .absolute()
            .left(px(wings.inset))
            .top(units(TOP))
            .w(px(wings.left))
            .max_h(units(room))
            .gap(units(16.))
            .child(self.room_panel(cx).min_h_0().overflow_hidden())
            .children(alone.then(|| self.join_panel(cx).flex_shrink_0()));
        let left = div().absolute().inset_0().child(rooms);
        let right = div().absolute().inset_0().child(
            self.server_panel(cx)
                .absolute()
                .right(px(wings.inset))
                .top(units(TOP))
                .w(px(wings.right))
                .max_h(units(room))
                .overflow_hidden(),
        );

        div()
            .relative()
            .size_full()
            .child(self.company_figures(wings, chrome, cx))
            .child(self.enter_from(left, -1., cx))
            .child(self.enter_from(right, 1., cx))
    }

    fn company_figures(&self, wings: Wings, chrome: Layout, cx: &App) -> Div {
        let c = palette(cx);
        let gap = wings.gap(chrome.width) / wings.scale;
        let tall = chrome.height / wings.scale;
        // A low window leaves less room above the ground.
        let size = FIGURE.min(tall * 0.46);
        let names = self.company();
        // The outer places need more room than a small window leaves.
        let places = if gap < 420. { 3 } else { SPOTS.len() };
        let people = names.iter().take(places).zip(SPOTS).rev();

        div()
            .absolute()
            .left(px(wings.inset + wings.left))
            .bottom(units(BOTTOM - 20.))
            .w(units(gap))
            .h(units(size * 1.6))
            .opacity(self.entry(cx))
            .children(people.filter_map(|(name, (x, y, _))| {
                let image = self.multiplayer.figures.get(name)?.clone()?;
                let left = gap * 0.5 + (x - 0.5) * size;

                Some(
                    div()
                        .absolute()
                        .left(units(left))
                        .bottom(units(y * size))
                        .size(units(size))
                        .child(img(image.body).size_full())
                        .child(
                            row().absolute().top_0().w_full().justify_center().child(
                                div()
                                    .px(units(9.))
                                    .py(units(2.))
                                    .bg(c.canvas.opacity(0.86))
                                    .g2(Curve::Chip)
                                    .text_size(units(13.))
                                    .line_height(units(18.))
                                    .child(name.clone()),
                            ),
                        ),
                )
            }))
    }

    fn instance_picker(&self, picker: InstancePicker, cx: &Context<Self>) -> Div {
        // Share the selected instance, but keep each popup and its trigger independent.
        let (label, menu_id, chip_id) = match picker {
            InstancePicker::Room => (tr!("使用实例"), "room-instance", "room-instance-chip"),
            InstancePicker::Server => {
                (tr!("保存在实例"), "server-instance", "server-instance-chip")
            }
        };

        let current = self.multiplayer_instance(cx);
        let options: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|item| item.directory.is_some())
            .map(|item| Choice::new(Some(item.id), item.name.clone()))
            .collect();
        let name = current
            .and_then(|id| self.library.instance(id))
            .map_or_else(|| tr!("选择目标实例").to_owned(), |item| item.name.clone());
        let enabled = !options.is_empty();
        let face = field_face(chip_id, name, false, false, cx);

        row()
            .flex_shrink_0()
            .justify_between()
            .h(units(46.))
            .pl(units(14.))
            .pr(units(5.))
            .bg(palette(cx).surface_raised.opacity(0.8))
            .g2(Curve::Control)
            .child(TEXT_LABEL.apply(muted(label, cx)).flex_shrink_0())
            .child(filter_menu(
                menu_id,
                tr!("目标实例"),
                move |open| face(open).state(ButtonState::disabled_if(!enabled)),
                options,
                current,
                &self.multiplayer.instance,
            ))
    }

    fn room_panel(&self, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let room = &self.multiplayer.room;
        let panel = stage_panel(cx)
            .flex()
            .flex_col()
            .p(units(PAD))
            .gap(units(14.));
        if !terracotta::supported() {
            return panel
                .child(heading(tr!("我的房间")))
                .child(muted(tr!("此平台暂无可用的陶瓦联机组件。"), cx));
        }

        let open = room.stop.is_some();
        let error = room.error.as_ref().map(|error| {
            status(
                format!("{} - {error}", tr!("陶瓦联机失败")),
                StatusTone::Danger,
                cx,
            )
        });
        let ready = matches!(
            room.state,
            Some(RoomState::HostOk { .. } | RoomState::GuestOk { .. })
        ) && !room.leaving;
        let (badge, tone) = match (open, ready) {
            (false, _) => (tr!("未开启"), c.text_muted),
            (true, false) => (tr!("准备中"), c.warning),
            (true, true) => (tr!("已开放"), c.accent),
        };
        let head = row()
            .justify_between()
            .child(heading(tr!("我的房间")))
            .child(
                row()
                    .gap(units(7.))
                    .text_size(units(13.))
                    .text_color(tone)
                    .child(div().size(units(7.)).rounded_full().bg(tone))
                    .child(badge),
            );
        let panel = panel.child(head).children(error);

        if !open {
            let running = self
                .multiplayer_instance(cx)
                .is_some_and(|id| self.game_launch.uses(id, None));
            let steps = [
                if running {
                    tr!("创建房间，继续使用正在运行的游戏")
                } else {
                    tr!("创建房间，所选实例会自动启动")
                },
                tr!("进入世界后，选择「对局域网开放」"),
                tr!("复制邀请，发给朋友"),
            ];

            return panel
                .child(muted(tr!("不用服务器，也能和朋友一起进入你的世界。"), cx))
                .child(column().gap(units(4.)).pt(units(6.)).children(
                    steps.into_iter().enumerate().map(|(index, step)| {
                        row()
                            .gap(units(12.))
                            .min_h(units(46.))
                            .child(
                                row()
                                    .flex_shrink_0()
                                    .justify_center()
                                    .size(units(30.))
                                    .bg(c.surface_pressed)
                                    .g2(Curve::Chip)
                                    .text_size(units(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child((index + 1).to_string()),
                            )
                            .child(div().flex_1().min_w_0().child(step))
                    }),
                ))
                .child(self.instance_picker(InstancePicker::Room, cx))
                .child(
                    stage_action("terracotta-host", tr!("创建房间"), false, true, cx)
                        .on_click(self.room_action(Action::Host, cx)),
                );
        }

        let members = match &room.state {
            Some(RoomState::HostOk { profiles, .. } | RoomState::GuestOk { profiles, .. })
                if ready =>
            {
                profiles.as_slice()
            }
            _ => &[],
        };
        let card = match &room.state {
            Some(RoomState::HostOk {
                room, invitation, ..
            }) if ready => self.invite_card(room, invitation.as_deref(), cx),
            Some(RoomState::GuestOk { url, .. }) if ready => self.guest_card(url, cx),
            _ => div(),
        };
        let own = self
            .library
            .selected_account()
            .map(|account| account.name.as_str());
        let list = column()
            .id("room-members")
            .gap_0()
            .min_h_0()
            .overflow_y_scroll()
            .children((!members.is_empty()).then(|| {
                row()
                    .gap(units(8.))
                    .pb(units(6.))
                    .child(TEXT_LABEL.apply(div().child(tr!("成员"))))
                    .child(TEXT_CAPTION.apply(muted(members.len().to_string(), cx)))
            }))
            .children(members.iter().map(|member| {
                let mine = own == Some(member.name.as_str());

                row()
                    .flex_shrink_0()
                    .justify_between()
                    .h(units(56.))
                    .border_t(STROKE_DIVIDER)
                    .border_color(c.border)
                    .child(
                        row()
                            .min_w_0()
                            .gap(units(10.))
                            .child(self.member_face(&member.name, cx))
                            .child(div().min_w_0().truncate().child(member.name.clone())),
                    )
                    .child(TEXT_CAPTION.apply(
                        muted(if mine { tr!("你") } else { tr!("已加入") }, cx).flex_shrink_0(),
                    ))
            }));

        panel
            .child(muted(room.status(), cx))
            .child(card)
            .child(list)
            .child(self.instance_picker(InstancePicker::Room, cx))
            .child(
                stage_button(
                    "leave-terracotta",
                    tr!("关闭联机"),
                    IconName::X,
                    (c.surface_pressed, c.danger),
                    !room.leaving,
                    cx,
                )
                .on_click(self.room_action(Action::Leave, cx)),
            )
    }

    fn member_face(&self, name: &str, cx: &App) -> Div {
        let known = self.multiplayer.figures.get(name).cloned().flatten();

        div()
            .flex_shrink_0()
            .size(units(36.))
            .overflow_hidden()
            .bg(palette(cx).surface_pressed)
            .rounded(units(6.))
            .children(known.map(|person| img(person.face).size_full().rounded(units(6.))))
    }

    fn room_action(
        &self,
        action: Action,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + use<> {
        Dispatch::new(cx, Self::multiplayer_action).click(action)
    }

    fn code_card(&self, label: &'static str, code: String, cx: &App) -> Div {
        let c = palette(cx);

        column()
            .flex_shrink_0()
            .gap(units(6.))
            .p(units(18.))
            .bg(c.surface_selected)
            .g2(Curve::Panel)
            .child(TEXT_CAPTION.apply(muted(label, cx)))
            .child(
                TEXT_MONO
                    .apply(div())
                    .truncate()
                    .text_size(units(19.))
                    .line_height(units(30.))
                    .child(code),
            )
    }

    fn invite_card(&self, code: &str, invitation: Option<&str>, cx: &Context<Self>) -> Div {
        let ready = invitation.is_some();
        let invitation = invitation.unwrap_or_default().to_owned();
        let code = code.to_owned();
        let copy = |value: String| {
            cx.listener(move |view, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                view.notify_success(tr!("已复制"), cx);
            })
        };

        self.code_card(tr!("房间码"), code.clone(), cx).child(
            row()
                .gap(units(8.))
                .pt(units(6.))
                .child(
                    div().flex_1().child(
                        stage_button(
                            "copy-invitation",
                            tr!("复制邀请"),
                            IconName::Copy,
                            (palette(cx).accent, palette(cx).on_accent),
                            ready,
                            cx,
                        )
                        .on_click(copy(invitation)),
                    ),
                )
                .child(
                    Button::new("copy-room", tr!("仅复制房间码"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(copy(code)),
                ),
        )
    }

    fn guest_card(&self, url: &ServerAddress, cx: &Context<Self>) -> Div {
        let selected = self.multiplayer_instance(cx);
        let blocked = selected.is_none_or(|id| self.launch_blocked(id));
        let address = url.to_string();

        self.code_card(tr!("房间地址"), address.clone(), cx).child(
            row()
                .gap(units(8.))
                .pt(units(6.))
                .child(
                    div().flex_1().child(
                        stage_button(
                            "launch-room",
                            tr!("启动并连接"),
                            IconName::Play,
                            (palette(cx).accent, palette(cx).on_accent),
                            !blocked,
                            cx,
                        )
                        .on_click(self.room_action(Action::Connect(selected, url.clone()), cx)),
                    ),
                )
                .child(
                    Button::new("copy-room-address", tr!("复制地址"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(address.clone()))
                        }),
                ),
        )
    }

    fn join_panel(&self, cx: &Context<Self>) -> Div {
        let code = &self.multiplayer.room.code;
        let blank = code.read(cx).value().trim().is_empty();
        let paste = Button::icon_only("paste-room", tr!("粘贴"), IconName::Copy)
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(|view, _, window, cx| {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(text) = text {
                    let code = view.multiplayer.room.code.clone();
                    code.update(cx, |code, cx| code.set_value(text, window, cx));
                    cx.notify();
                }
            }));

        stage_panel(cx)
            .flex()
            .flex_col()
            .px(units(PAD))
            .py(units(18.))
            .gap(units(14.))
            .child(heading(tr!("加入朋友的房间")))
            .child(
                row()
                    .gap(units(8.))
                    .child(div().flex_1().min_w_0().child(search_field_on(
                        "terracotta-code",
                        tr!("房间邀请或房间码"),
                        false,
                        code,
                        palette(cx).surface_raised,
                        cx,
                    )))
                    .child(paste)
                    .child(
                        Button::new("terracotta-join", tr!("加入"))
                            .tile()
                            .variant(if blank {
                                ButtonVariant::Outline
                            } else {
                                ButtonVariant::Primary
                            })
                            .state(ButtonState::disabled_if(blank))
                            .on_click(self.room_action(Action::Join, cx)),
                    ),
            )
    }

    fn server_panel(&self, cx: &Context<Self>) -> Div {
        let state = &self.multiplayer;
        let selected = self.multiplayer_instance(cx);
        let ready = selected.is_some() && state.read_error.is_none();
        let adding = ready && state.adding_to == selected;
        let online = state
            .pings
            .values()
            .filter(|ping| matches!(ping, Ping::Online(_)))
            .count();
        let summary = (!state.servers.is_empty())
            .then(|| TEXT_DETAIL.apply(muted(tr_format!("{} 个在线", online), cx)));
        let refresh = (!state.servers.is_empty()).then(|| {
            Button::labeled_icon("refresh-servers", tr!("刷新"), IconName::RefreshCw)
                .tile()
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, _, cx| {
                    let ids: Vec<_> = view.multiplayer.servers.iter().map(|s| s.id).collect();
                    for id in ids {
                        view.ping_server(id, cx);
                    }
                }))
        });
        let add = (ready && !adding).then(|| {
            stage_button(
                "server-add",
                tr!("添加服务器"),
                IconName::Plus,
                (palette(cx).surface_pressed, palette(cx).text),
                true,
                cx,
            )
            .track_focus(&state.add_focus)
            .on_click(self.room_action(Action::Add, cx))
        });
        let message = if selected.is_none() {
            Some(tr!("安装实例后即可保存和直连服务器。"))
        } else if ready && !adding && state.servers.is_empty() {
            Some(tr!("把常去的服务器放在这里，启动游戏后会直接进入。"))
        } else {
            None
        };
        let error = state.read_error.as_ref().map(|error| {
            status(
                format!("{} - {error}", tr!("读取服务器列表失败")),
                StatusTone::Danger,
                cx,
            )
        });
        let credit = Button::new(
            "terracotta-project",
            "Terracotta - © burningtnt - AGPL-3.0-or-later",
        )
        .tile()
        .size(ControlSize::Small)
        .variant(ButtonVariant::Ghost)
        .on_click(|_, _, cx| cx.open_url("https://github.com/burningtnt/Terracotta"));

        stage_panel(cx)
            .flex()
            .flex_col()
            .p(units(PAD))
            .pb(units(12.))
            .gap(units(12.))
            .child(
                row()
                    .gap(units(10.))
                    .child(heading(tr!("服务器")))
                    .children(summary)
                    .child(div().flex_1())
                    .children(refresh),
            )
            .child(self.instance_picker(InstancePicker::Server, cx))
            .children(error)
            .child(
                column()
                    .id("server-list")
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(units(8.))
                    .children(message.map(|message| muted(message, cx)))
                    .children(adding.then(|| self.server_form(cx)))
                    .children(
                        state
                            .servers
                            .iter()
                            .map(|server| self.server_card(server, selected, cx)),
                    ),
            )
            .children(add)
            .child(row().flex_shrink_0().justify_center().child(credit))
    }

    fn server_form(&self, cx: &Context<Self>) -> Div {
        let state = &self.multiplayer;
        let c = palette(cx);
        let blank = state.address.read(cx).value().trim().is_empty();

        column()
            .flex_shrink_0()
            .gap(units(12.))
            .p(units(16.))
            .bg(c.surface_raised)
            .g2(Curve::Panel)
            .child(text_field_on(
                "server-name",
                tr!("服务器名称"),
                &state.name,
                None,
                c.surface,
                cx,
            ))
            .child(text_field_on(
                "server-address",
                tr!("服务器地址"),
                &state.address,
                None,
                c.surface,
                cx,
            ))
            .child(
                row()
                    .justify_end()
                    .gap(units(8.))
                    .child(
                        Button::new("server-cancel", tr!("取消"))
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .on_click(self.room_action(Action::Close, cx)),
                    )
                    .child(
                        Button::new("server-save", tr!("保存"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(blank))
                            .on_click(self.room_action(Action::Save, cx)),
                    ),
            )
    }

    fn server_card(
        &self,
        server: &SavedServer,
        selected: Option<ItemId>,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let id = server.id;
        let blocked = selected.is_none_or(|id| self.launch_blocked(id));
        let ping = self.multiplayer.pings.get(&id);
        let (detail, tone): (SharedString, _) = match ping {
            Some(Ping::Online(info)) => (
                format!(
                    "{} ms · {}/{} · {}",
                    info.latency.as_millis(),
                    info.players.online,
                    info.players.max,
                    info.version.name,
                )
                .into(),
                c.accent,
            ),
            Some(Ping::Unreachable) => (tr!("服务器未响应").into(), c.warning),
            _ => (tr!("正在检查服务器").into(), c.text_muted),
        };
        let lost = matches!(ping, Some(Ping::Unreachable));
        let (label, action, stuck) = if lost {
            (tr!("重试"), Action::Ping(id), false)
        } else {
            let connect = Action::Connect(selected, server.address.clone());
            (tr!("进入"), connect, blocked)
        };
        let enter = Button::new(format!("server-connect-{id}"), label)
            .tile()
            .variant(ButtonVariant::Secondary)
            .state(ButtonState::disabled_if(stuck))
            .on_click(self.room_action(action, cx));

        row()
            .flex_shrink_0()
            .gap(units(13.))
            .h(units(86.))
            .px(units(14.))
            .bg(c.surface_raised.opacity(0.8))
            .g2(Curve::Panel)
            .child(
                row()
                    .flex_shrink_0()
                    .justify_center()
                    .size(units(42.))
                    .bg(server_color(&server.address.to_string()).opacity(if lost {
                        0.4
                    } else {
                        1.
                    }))
                    .g2(Curve::Control)
                    .text_color(gpui_kit::white())
                    .child(sized_icon(IconName::Server, ICON_MEDIUM)),
            )
            .child(
                column()
                    .gap(units(1.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(units(15.))
                            .line_height(units(21.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(server.name.clone()),
                    )
                    .child(TEXT_CAPTION.apply(muted(server.address.to_string(), cx).truncate()))
                    .child(TEXT_CAPTION.apply(div().truncate().text_color(tone).child(detail))),
            )
            .child(enter)
            .child(self.server_menu(server, cx))
    }

    fn server_menu(&self, server: &SavedServer, cx: &Context<Self>) -> AnyElement {
        let id = server.id;
        let address = server.address.to_string();
        let owner = cx.weak_entity();
        let trigger = Button::icon_only(
            format!("server-actions-{id}"),
            tr!("更多操作"),
            IconName::Ellipsis,
        )
        .size(ControlSize::Small)
        .variant(ButtonVariant::Ghost);

        menu::attach(
            format!("server-menu-{id}"),
            trigger,
            MouseButton::Left,
            server.name.clone(),
            move |popup, cx| {
                let act = |action: Action| {
                    let owner = owner.clone();
                    move |window: &mut Window, cx: &mut App| {
                        let _ = owner.update(cx, |view, cx| {
                            view.multiplayer_action(action.clone(), window, cx);
                        });
                    }
                };

                vec![
                    menu::entry(
                        0,
                        tr!("检查状态"),
                        IconName::RefreshCw,
                        false,
                        popup.clone(),
                        cx,
                        act(Action::Ping(id)),
                    ),
                    menu::entry(
                        1,
                        tr!("复制地址"),
                        IconName::Copy,
                        false,
                        popup.clone(),
                        cx,
                        move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(address.clone()));
                        },
                    ),
                    menu::entry(
                        2,
                        tr!("移除"),
                        IconName::Trash,
                        true,
                        popup,
                        cx,
                        act(Action::Remove(id)),
                    ),
                ]
            },
        )
    }
}
