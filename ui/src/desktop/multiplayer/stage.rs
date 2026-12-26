//! One instance selection for room play and saved servers.
mod lounge;
pub(in crate::desktop) use lounge::Lounge;

use super::*;
use crate::design_system::{
    Button, ButtonState, ButtonVariant, Continuous as _, ControlSize, Curve, IconName, InputState,
    StatusTone, palette, sized_icon, status, tokens::*,
};
use crate::desktop::staging::{
    BOTTOM, TOP, field_face, filter_menu, scrollbar_lane, stage_button, stage_title,
    subtle_material, units,
};
use crate::desktop::{
    home::Wings,
    widgets::{column, menu, muted, row},
};
use crate::minecraft::multiplayer::terracotta::{self, RoomState};
use bamboo_ui_home::{layout::Layout, motion::Slot, stage::Command, terrain::Shot};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, Hsla, InteractiveElement as _, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, hsla, px,
};

const TOUCH: bool = cfg!(target_os = "android");
const HEAD: f32 = if TOUCH { 38. } else { 46. };
const ABOVE: f32 = if TOUCH { 8. } else { TOP };
const BELOW: f32 = if TOUCH { logical::SPACE_S2 } else { BOTTOM };
const GAP: f32 = if TOUCH {
    logical::SPACE_S2
} else {
    logical::SPACE_S4
};
const PAD: f32 = if TOUCH {
    logical::SPACE_S3
} else {
    logical::SPACE_S5
};
/// The narrowest scene whose header holds the instance picker and both scene controls.
const PICKER_ROOM: f32 = BREAKPOINT_PICKER_ROOM;

fn panel_action(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    icon: Option<IconName>,
    variant: ButtonVariant,
    ready: bool,
) -> Button {
    let button = match icon {
        Some(glyph) => Button::labeled_icon(id, label, glyph),
        None => Button::new(id, label),
    };
    button
        .tile()
        .variant(variant)
        .state(ButtonState::disabled_if(!ready))
}

#[cfg(target_os = "android")]
fn summary_action(
    title: &'static str,
    hint: &'static str,
    button: Option<Button>,
    cx: &App,
) -> Div {
    row()
        .gap(ui_length(SPACE_S2))
        .child(
            column()
                .min_w_0()
                .flex_1()
                .gap(ui_length(SPACE_MICRO))
                .child(heading(title))
                .child(TEXT_CAPTION.apply(muted(hint, cx))),
        )
        .children(button.map(|button| button.min_width(FOOTER_ACTION_MIN_WIDTH)))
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
    let style = if TOUCH { TEXT_CARD_TITLE } else { TEXT_H2 };
    style.apply(div().child(title))
}

fn panel(cx: &App) -> Div {
    let c = palette(cx);
    column()
        .flex_shrink_0()
        .when_else(
            TOUCH,
            |panel| subtle_material(panel, c.surface, 1., c),
            |panel| panel.bg(c.surface).g2(Curve::Floating),
        )
        .px(units(PAD))
        .py(units(if TOUCH { logical::SPACE_S2 } else { PAD }))
        .gap(units(GAP))
}

/// The controls keep the same scroll handle and item order with or without the island.
struct RoomLayout {
    scene: Option<Slot>,
    inset: f32,
    controls: f32,
    picker_above: bool,
}

impl RoomLayout {
    fn new(wings: Wings, chrome: Layout, staged: bool, titled: bool) -> Self {
        let scene = staged.then(|| AppShell::company_slot(wings, chrome));
        let picker_above =
            titled && scene.is_some_and(|slot| slot.width >= PICKER_ROOM * wings.scale);
        let (inset, controls) = if staged {
            (wings.inset, wings.right)
        } else {
            (chrome.inset, chrome.inner())
        };

        Self {
            scene,
            inset,
            controls,
            picker_above,
        }
    }
}

impl AppShell {
    pub(in crate::desktop) fn company_slot(wings: Wings, chrome: Layout) -> Slot {
        Slot {
            width: wings.gap(chrome.width) - 28. * wings.scale,
            height: chrome.height - chrome.header - (ABOVE + BELOW + HEAD) * wings.scale,
            ..Slot::default()
        }
    }

    pub(in crate::desktop) fn multiplayer_stage(
        &self,
        wings: Wings,
        chrome: Layout,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let layout = RoomLayout::new(wings, chrome, self.appearance.staged, self.bar_names_page());
        let join = self.show_join_panel();
        let attribution = "Terracotta - © burningtnt - AGPL-3.0-or-later";
        let credit = Button::new("terracotta-project", attribution)
            .tile()
            .size(ControlSize::Small)
            .variant(ButtonVariant::Ghost)
            .on_click(|_, _, cx| cx.open_url("https://github.com/burningtnt/Terracotta"));
        let actions = column()
            .id("multiplayer-controls")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.multiplayer.scroll)
            .gap(units(GAP))
            .child(self.room_panel(cx))
            .children(join.then(|| self.join_panel(cx)))
            .child(self.server_panel(cx))
            .child(row().flex_shrink_0().justify_center().child(credit));
        let bar = Scrollbar::vertical(&self.multiplayer.scroll).id("multiplayer-scrollbar");
        let lane = if TOUCH {
            div()
                .absolute()
                .inset_0()
                .child(bar.mode(ScrollbarMode::Scrolling))
        } else {
            scrollbar_lane(bar, self.appearance.ui_scale())
        };
        let show_title = layout.scene.is_none() && !self.bar_names_page();
        let rail = column()
            .absolute()
            .right(px(layout.inset))
            .top(units(ABOVE))
            .w(px(layout.controls))
            .bottom(units(BELOW))
            .gap(units(GAP))
            .children((!layout.picker_above).then(|| {
                row()
                    .flex_shrink_0()
                    .gap(units(GAP))
                    .children(show_title.then(|| heading(tr!("多人联机"))))
                    .child(self.instance_picker(!show_title, cx).flex_1().min_w_0())
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(actions)
                    .child(lane),
            );

        let page = div().relative().size_full();
        let Some(slot) = layout.scene else {
            return page.child(rail);
        };
        let scene = self.room_scene(slot, wings, layout.picker_above, window, cx);

        page.child(self.enter_from(div().absolute().inset_0().child(rail), 1., cx))
            .child(self.enter_from(div().absolute().inset_0().child(scene), -1., cx))
    }

    fn room_scene(
        &self,
        slot: Slot,
        wings: Wings,
        picker_above: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let height = slot.height / wings.scale + HEAD;
        let width = slot.width / wings.scale;
        let rig = self.home.scene.read(cx).rig();
        let (label, icon, next) = if rig.shot == Shot::Panorama {
            (tr!("查看玩家"), IconName::Shrink, Shot::Cabin)
        } else {
            (tr!("查看全岛"), IconName::Maximize, Shot::Panorama)
        };
        let camera = Button::icon_only("lobby-camera", label, icon)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(move |view, _, _, cx| view.camera(Command::View(next), cx)));
        // The instance also sets the landscape, so its picker takes the place of the
        // heading when the top bar shows that. The room controls gain a row.
        let titled = self.bar_names_page();
        let lead = if picker_above {
            self.instance_picker(false, cx)
                .flex_1()
                .min_w_0()
                .mr(units(GAP))
        } else if titled {
            div().flex_1()
        } else {
            let title = stage_title(tr!("多人联机"), cx);
            if TOUCH {
                let size = if width < 290. { 20. } else { 26. };
                title.text_size(units(size)).line_height(units(HEAD))
            } else {
                title
            }
        };
        let title = row()
            .justify_between()
            .h(units(HEAD))
            .flex_shrink_0()
            .child(lead)
            .child(
                row()
                    .gap(ui_length(SPACE_S1))
                    // The scene shows through between loose buttons on a phone.
                    .when(TOUCH, |group| {
                        let c = palette(cx);
                        subtle_material(group, c.surface, 1., c)
                    })
                    .child(self.pose_button(width, cx))
                    .child(camera),
            );
        column()
            .absolute()
            .gap(if TOUCH { SPACE_S0 } else { SPACE_S3 })
            .left(px(wings.inset))
            .top(units(ABOVE))
            .w(units(width))
            .h(units(height))
            .child(title)
            .child(self.company_figures(slot, wings.scale, window, cx))
    }

    fn instance_picker(&self, labeled: bool, cx: &Context<Self>) -> Div {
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
        let face = field_face("multiplayer-instance-chip", name, false, false, cx);
        row()
            .flex_shrink_0()
            .gap(ui_length(SPACE_S4))
            .h(units(HEAD))
            .children(labeled.then(|| TEXT_LABEL.apply(muted(tr!("使用实例"), cx)).flex_shrink_0()))
            .child(div().flex_1().min_w_0().child(filter_menu(
                "multiplayer-instance",
                tr!("目标实例"),
                move |open| face(open).state(ButtonState::disabled_if(!enabled)),
                options,
                current,
                &self.multiplayer.instance,
            )))
    }

    fn room_panel(&self, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let room = &self.multiplayer.room;
        let panel = panel(cx);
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
        if !open {
            let selected = self.multiplayer_instance(cx);
            let hint = if selected.is_none() {
                tr!("可为已打开的游戏建房。进入世界后，请选择「对局域网开放」。")
            } else if selected.is_some_and(|id| self.game_launch.uses(id, None)) {
                tr!("在游戏里选择「对局域网开放」，就能邀请朋友加入。")
            } else if TOUCH {
                tr!("创建后启动游戏，进入世界后选择「对局域网开放」邀请朋友")
            } else {
                tr!("创建后会启动游戏。进入世界，选择「对局域网开放」即可邀请朋友。")
            };
            let create = panel_action(
                "terracotta-host",
                tr!("创建房间"),
                Some(IconName::Plus),
                ButtonVariant::Primary,
                true,
            )
            .on_click(self.room_action(Action::Host, cx));

            #[cfg(target_os = "android")]
            return panel
                .child(summary_action(tr!("我的房间"), hint, Some(create), cx))
                .children(error);

            #[cfg(not(target_os = "android"))]
            return panel
                .child(
                    row()
                        .justify_between()
                        .child(heading(tr!("我的房间")))
                        .child(create),
                )
                .children(error)
                .child(muted(hint, cx));
        }
        let guest = matches!(room.state, Some(RoomState::GuestOk { .. }));
        let title = if guest {
            tr!("当前房间")
        } else {
            tr!("我的房间")
        };
        let badge = if guest {
            tr!("已加入")
        } else {
            tr!("已开放")
        };
        let leave = Button::labeled_icon("leave-terracotta", tr!("关闭联机"), IconName::X)
            .variant(ButtonVariant::Ghost)
            .when(!TOUCH, |button| button.size(ControlSize::Small))
            .state(ButtonState::disabled_if(room.leaving));
        let head = row()
            .gap(ui_length(if TOUCH { SPACE_TIGHT } else { SPACE_S3 }))
            .child(heading(title))
            .children(ready.then(|| {
                row()
                    .gap(ui_length(SPACE_S2))
                    .text_size(ui_length(TEXT_LABEL.size))
                    .text_color(c.accent)
                    .child(
                        div()
                            .size(ui_length(METRIC_STATUS_DOT))
                            .rounded_full()
                            .bg(c.accent),
                    )
                    .child(badge)
            }))
            .child(div().flex_1())
            .child(leave.on_click(self.room_action(Action::Leave, cx)));
        let waiting = !ready
            || matches!(
                room.state,
                Some(RoomState::HostOk {
                    invitation: None,
                    ..
                })
            );
        let panel = panel
            .child(head)
            .children(error)
            .children(waiting.then(|| muted(room.status(), cx)));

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
            .gap_0()
            .flex_shrink_0()
            .children((!members.is_empty()).then(|| {
                row()
                    .gap(ui_length(SPACE_S2))
                    .pb(ui_length(SPACE_TIGHT))
                    .child(TEXT_LABEL.apply(div().child(tr!("成员"))))
                    .child(TEXT_CAPTION.apply(muted(members.len().to_string(), cx)))
            }))
            .children(members.chunks(2).map(|pair| {
                let mut line = row().gap(ui_length(SPACE_S4)).flex_shrink_0();
                for member in pair {
                    let name = member.name.clone();
                    let mine = own == Some(name.as_str());
                    let visible = !self.appearance.staged || self.member_visible(&name);
                    let entry = row()
                        .flex_1()
                        .min_w_0()
                        .h(ui_length(METRIC_PANEL_ROW))
                        .gap(ui_length(SPACE_S2))
                        .children(self.appearance.staged.then(|| self.member_face(&name, cx)))
                        .child(div().min_w_0().truncate().child(name.clone()))
                        .children(mine.then(|| TEXT_CAPTION.apply(muted(tr!("你"), cx))))
                        .children((!visible).then(|| sized_icon(IconName::Eye, ICON_SMALL)));
                    let entry = if visible {
                        entry
                    } else {
                        let label = tr_format!("在岛上查看 {}", name);
                        let button = Button::with_content(
                            SharedString::from(format!("show-member-{name}")),
                            label,
                            entry,
                        )
                        .variant(ButtonVariant::Ghost)
                        .full_width()
                        .padding(SPACE_S0, SPACE_S0)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.show_member(&name, cx);
                            view.camera(Command::View(Shot::Cabin), cx);
                        }));
                        div().flex_1().min_w_0().child(button)
                    };
                    line = line.child(entry);
                }

                if pair.len() == 1 {
                    line = line.child(div().flex_1());
                }

                line
            }));

        panel
            .children((!TOUCH || ready).then_some(card))
            .children((!TOUCH || !members.is_empty()).then_some(list))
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
            .gap(ui_length(SPACE_TIGHT))
            .p(ui_length(if TOUCH { SPACE_COMPACT } else { SPACE_S4 }))
            .bg(c.surface_selected)
            .g2(Curve::Panel)
            .child(TEXT_CAPTION.apply(muted(label, cx)))
            .child(
                TEXT_MONO
                    .apply(div())
                    .truncate()
                    .text_size(ui_length(TEXT_H2.size))
                    .line_height(ui_length(TEXT_H1.line_height))
                    .child(code),
            )
    }

    fn invite_card(&self, code: &str, invitation: Option<&str>, cx: &Context<Self>) -> Div {
        let ready = invitation.is_some();
        let invitation = invitation.unwrap_or_default().to_owned();
        let code = code.to_owned();

        self.code_card(tr!("房间码"), code.clone(), cx).child(
            row()
                .gap(ui_length(SPACE_S2))
                .pt(ui_length(SPACE_TIGHT))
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
                        .on_click(self.room_action(Action::Copy(invitation), cx)),
                    ),
                )
                .child(
                    panel_action(
                        "copy-room",
                        tr!("仅复制房间码"),
                        None,
                        ButtonVariant::Secondary,
                        true,
                    )
                    .on_click(self.room_action(Action::Copy(code), cx)),
                ),
        )
    }

    fn guest_card(&self, url: &ServerAddress, cx: &Context<Self>) -> Div {
        let selected = self.multiplayer_instance(cx);
        let blocked = selected.is_none_or(|id| self.launch_blocked(id));
        let address = url.to_string();

        self.code_card(tr!("房间地址"), address.clone(), cx).child(
            row()
                .gap(ui_length(SPACE_S2))
                .pt(ui_length(SPACE_TIGHT))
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
                    panel_action(
                        "copy-room-address",
                        tr!("复制地址"),
                        None,
                        ButtonVariant::Secondary,
                        true,
                    )
                    .on_click(self.room_action(Action::Copy(address), cx)),
                ),
        )
    }

    fn join_panel(&self, cx: &Context<Self>) -> Div {
        let code = &self.multiplayer.room.code;
        let blank = code.read(cx).value().trim().is_empty();
        let paste = Button::icon_only("paste-room", tr!("粘贴"), IconName::Copy)
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|view, _, window, cx| {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(text) = text {
                    let code = view.multiplayer.room.code.clone();
                    code.update(cx, |code, cx| code.set_value(text, window, cx));
                    cx.notify();
                }
            }));

        panel(cx).child(heading(tr!("加入朋友的房间"))).child(
            row()
                .gap(ui_length(SPACE_S2))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(crate::design_system::inline_text_field(
                            "terracotta-code",
                            tr!("房间邀请或房间码"),
                            code,
                            palette(cx).control_surface(),
                            cx,
                        )),
                )
                .child(paste)
                .child(
                    panel_action(
                        "terracotta-join",
                        tr!("加入"),
                        None,
                        if blank {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Primary
                        },
                        !blank,
                    )
                    .min_width(if TOUCH {
                        BUTTON_MIN_WIDTH_SMALL
                    } else {
                        CONTROL_DESKTOP_MIN_TARGET
                    })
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
            Button::icon_only("refresh-servers", tr!("刷新"), IconName::RefreshCw)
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
            panel_action(
                "server-add",
                tr!("添加服务器"),
                Some(IconName::Plus),
                ButtonVariant::Secondary,
                true,
            )
            .track_focus(&state.add_focus)
            .on_click(self.room_action(Action::Add, cx))
        });
        let message = if selected.is_none() {
            Some(tr!("安装实例后即可保存和直连服务器。"))
        } else if ready && !adding && state.servers.is_empty() {
            Some(if TOUCH {
                tr!("保存常去的服务器，启动后直接进入")
            } else {
                tr!("把常去的服务器放在这里，启动游戏后会直接进入。")
            })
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
        #[cfg(target_os = "android")]
        if let Some(hint) = message
            && state.servers.is_empty()
        {
            return panel(cx)
                .child(summary_action(tr!("服务器"), hint, add, cx))
                .children(error);
        }

        panel(cx)
            .child(
                row()
                    .gap(ui_length(SPACE_COMPACT))
                    .child(heading(tr!("服务器")))
                    .children(summary)
                    .child(div().flex_1())
                    .children(refresh)
                    .children(add),
            )
            .children(error)
            .child(
                column()
                    .flex_shrink_0()
                    .gap(ui_length(SPACE_S2))
                    .children(message.map(|message| muted(message, cx)))
                    .children(adding.then(|| self.server_form(cx)))
                    .children(
                        state
                            .servers
                            .iter()
                            .map(|server| self.server_card(server, selected, cx)),
                    ),
            )
    }

    fn server_form(&self, cx: &Context<Self>) -> Div {
        let state = &self.multiplayer;
        let c = palette(cx);
        let blank = state.address.read(cx).value().trim().is_empty();

        let field = |id, label, input: &Entity<InputState>| {
            use gpui_kit::IntoElement as _;

            crate::design_system::text_field_on(id, label, input, None, c.surface, cx)
                .into_any_element()
        };

        column()
            .flex_shrink_0()
            .gap(ui_length(SPACE_S3))
            .p(ui_length(SPACE_S4))
            .bg(c.surface_raised)
            .g2(Curve::Panel)
            .child(field("server-name", tr!("服务器名称"), &state.name))
            .child(field("server-address", tr!("服务器地址"), &state.address))
            .child(
                row()
                    .justify_end()
                    .gap(ui_length(SPACE_S2))
                    .child(
                        panel_action(
                            "server-cancel",
                            tr!("取消"),
                            None,
                            ButtonVariant::Ghost,
                            true,
                        )
                        .on_click(self.room_action(Action::Close, cx)),
                    )
                    .child(
                        panel_action(
                            "server-save",
                            tr!("保存"),
                            None,
                            ButtonVariant::Primary,
                            !blank,
                        )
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
        // Some servers disable status queries but still allow direct connections.
        let connect = Action::Connect(selected, server.address.clone());
        let (label, action, stuck, secondary) = if lost && !blocked {
            (
                tr!("重试"),
                Action::Ping(id),
                false,
                (tr!("启动并连接"), IconName::Play, connect),
            )
        } else {
            (
                tr!("进入"),
                connect,
                blocked,
                (tr!("检查状态"), IconName::RefreshCw, Action::Ping(id)),
            )
        };
        let enter = panel_action(
            format!("server-connect-{id}"),
            label,
            None,
            ButtonVariant::Secondary,
            !stuck,
        )
        .on_click(self.room_action(action, cx));

        row()
            .flex_shrink_0()
            .gap(ui_length(if TOUCH { SPACE_TIGHT } else { SPACE_S3 }))
            .h(ui_length(if TOUCH {
                METRIC_SERVER_ROW_COMPACT
            } else {
                METRIC_SERVER_ROW
            }))
            .px(ui_length(if TOUCH { SPACE_TIGHT } else { SPACE_S4 }))
            .bg(c.surface_raised.opacity(0.8))
            .g2(Curve::Panel)
            .child(
                row()
                    .flex_shrink_0()
                    .justify_center()
                    .size(ui_length(METRIC_AVATAR_SERVER))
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
                    .gap(ui_length(SPACE_MICRO))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(ui_length(TEXT_ACTION.size))
                            .line_height(ui_length(TEXT_BODY.line_height))
                            .font_weight(FontWeight::MEDIUM)
                            .child(server.name.clone()),
                    )
                    .child(TEXT_CAPTION.apply(muted(server.address.to_string(), cx).truncate()))
                    .child(TEXT_CAPTION.apply(div().truncate().text_color(tone).child(detail))),
            )
            .child(enter)
            .child(self.server_menu(server, secondary, cx))
    }

    fn server_menu(
        &self,
        server: &SavedServer,
        secondary: (&'static str, IconName, Action),
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = server.id;
        let (label, icon, action) = secondary;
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
                    menu::entry(0, label, icon, false, popup.clone(), cx, act(action)),
                    menu::entry(
                        1,
                        tr!("复制地址"),
                        IconName::Copy,
                        false,
                        popup.clone(),
                        cx,
                        act(Action::Copy(address.clone())),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_room_keeps_the_picker_and_all_controls_in_the_scroll_column() {
        for (width, touch) in [(800., false), (528., false), (528., true)] {
            for scale in [1., 1.25] {
                let chrome = Layout::new(width, 360., scale, touch);
                let wings = Wings::new(width, scale);
                let layout = RoomLayout::new(wings, chrome, false, touch);
                assert!(layout.scene.is_none());
                assert!(!layout.picker_above);
                assert!((layout.controls + 2. * layout.inset - width).abs() < 0.1);
                assert!(layout.controls > PICKER_ROOM * scale);
            }
        }
    }

    #[test]
    fn company_view_clears_the_actions_and_header_in_landscape() {
        for (width, height, right, above) in [(772., 360., 362., true), (600., 300., 300., false)] {
            let layout = Layout::new(width, height, 1., true);
            let wings = Wings {
                inset: 24.,
                left: 0.,
                right,
                scale: 1.,
            };
            let slot = AppShell::company_slot(wings, layout);
            assert!(slot.width >= 220.);
            assert_eq!(slot.width >= PICKER_ROOM, above);
            assert!(slot.height > 0.);
            assert_eq!(slot.width + 2. * wings.inset + 28. + right, width);
            assert_eq!(layout.header + ABOVE + HEAD + slot.height + BELOW, height);
        }
    }
}
