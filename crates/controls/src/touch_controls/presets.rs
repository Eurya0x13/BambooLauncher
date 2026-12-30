use super::{
    BINDING_MOUSE_LEFT, BINDING_MOUSE_RIGHT, KEY_ESCAPE, KEY_F5, KEY_LEFT_CONTROL, KEY_LEFT_SHIFT,
    KEY_SPACE, PresetKind, TouchLookSettings, TouchProfile, TouchWidget, TriggerMode, WidgetAnchor,
    WidgetKind, WidgetShape, WidgetVisibility,
};

#[allow(clippy::too_many_arguments)]
fn button(
    id: &str,
    label: &str,
    description: &str,
    anchor: WidgetAnchor,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    shape: WidgetShape,
    binding: i32,
    trigger: TriggerMode,
    drag_look: bool,
) -> TouchWidget {
    TouchWidget {
        id: id.into(),
        kind: WidgetKind::Button,
        visibility: WidgetVisibility::InGame,
        anchor,
        x,
        y,
        width,
        height,
        hitbox_pad: 6.0,
        opacity: 0.78,
        shape,
        label: label.into(),
        description: description.into(),
        binding,
        trigger,
        drag_look,
        ..TouchWidget::default()
    }
}

fn menu_assist_widgets(zh: bool) -> Vec<TouchWidget> {
    vec![
        TouchWidget {
            id: "menu-shift".into(),
            kind: WidgetKind::Button,
            visibility: WidgetVisibility::Menu,
            anchor: WidgetAnchor::BottomLeft,
            x: 16.0,
            y: 22.0,
            width: 62.0,
            height: 44.0,
            hitbox_pad: 6.0,
            opacity: 0.82,
            shape: WidgetShape::Rounded,
            label: "Shift".into(),
            description: if zh {
                "快捷移动物品"
            } else {
                "Quick move"
            }
            .into(),
            binding: KEY_LEFT_SHIFT,
            trigger: TriggerMode::Toggle,
            ..TouchWidget::default()
        },
        TouchWidget {
            id: "menu-right".into(),
            kind: WidgetKind::Button,
            visibility: WidgetVisibility::Menu,
            anchor: WidgetAnchor::BottomLeft,
            x: 86.0,
            y: 22.0,
            width: 62.0,
            height: 44.0,
            hitbox_pad: 6.0,
            opacity: 0.82,
            shape: WidgetShape::Rounded,
            label: if zh { "拆分" } else { "Split" }.into(),
            description: if zh {
                "右键拆分堆叠"
            } else {
                "Right-click split"
            }
            .into(),
            binding: BINDING_MOUSE_RIGHT,
            trigger: TriggerMode::Toggle,
            ..TouchWidget::default()
        },
        TouchWidget {
            id: "menu-esc".into(),
            kind: WidgetKind::Button,
            visibility: WidgetVisibility::Menu,
            anchor: WidgetAnchor::TopLeft,
            x: 16.0,
            y: 14.0,
            width: 52.0,
            height: 36.0,
            hitbox_pad: 6.0,
            opacity: 0.82,
            shape: WidgetShape::Rounded,
            label: "Esc".into(),
            description: if zh {
                "返回或关闭界面"
            } else {
                "Close screen"
            }
            .into(),
            binding: KEY_ESCAPE,
            trigger: TriggerMode::TapDown,
            ..TouchWidget::default()
        },
    ]
}

pub fn preset_profile(preset: PresetKind, zh: bool) -> TouchProfile {
    let mut widgets = match preset {
        PresetKind::TwoFinger | PresetKind::Custom => vec![
            TouchWidget {
                id: "move-joystick".into(),
                kind: WidgetKind::Joystick,
                visibility: WidgetVisibility::InGame,
                anchor: WidgetAnchor::BottomLeft,
                x: 24.0,
                y: 22.0,
                width: 132.0,
                height: 132.0,
                hitbox_pad: 12.0,
                opacity: 0.72,
                shape: WidgetShape::Circle,
                label: if zh { "移动" } else { "Move" }.into(),
                description: if zh {
                    "虚拟摇杆（上推锁定疾跑）"
                } else {
                    "Virtual joystick with sprint lock"
                }
                .into(),
                floating: true,
                sprint_lock: true,
                deadzone: 0.18,
                sprint_binding: KEY_LEFT_CONTROL,
                ..TouchWidget::default()
            },
            button(
                "attack",
                if zh { "挖" } else { "Dig" },
                if zh {
                    "攻击或挖掘（拖动可转视角）"
                } else {
                    "Attack or mine (drag to look)"
                },
                WidgetAnchor::BottomRight,
                96.0,
                22.0,
                62.0,
                62.0,
                WidgetShape::Circle,
                BINDING_MOUSE_LEFT,
                TriggerMode::Hold,
                true,
            ),
            button(
                "use",
                if zh { "放" } else { "Use" },
                if zh {
                    "放置或使用（拖动可转视角）"
                } else {
                    "Place or use (drag to look)"
                },
                WidgetAnchor::BottomRight,
                20.0,
                36.0,
                58.0,
                58.0,
                WidgetShape::Circle,
                BINDING_MOUSE_RIGHT,
                TriggerMode::Hold,
                true,
            ),
            button(
                "jump",
                if zh { "跳" } else { "Jump" },
                if zh {
                    "跳跃（拖动可转视角）"
                } else {
                    "Jump (drag to look)"
                },
                WidgetAnchor::BottomRight,
                22.0,
                110.0,
                56.0,
                56.0,
                WidgetShape::Circle,
                KEY_SPACE,
                TriggerMode::Hold,
                true,
            ),
            button(
                "sneak",
                if zh { "蹲" } else { "Sneak" },
                if zh { "潜行切换" } else { "Toggle sneak" },
                WidgetAnchor::BottomRight,
                96.0,
                104.0,
                48.0,
                48.0,
                WidgetShape::Circle,
                KEY_LEFT_SHIFT,
                TriggerMode::Toggle,
                false,
            ),
            button(
                "inventory",
                if zh { "包" } else { "Bag" },
                if zh { "打开背包" } else { "Inventory" },
                WidgetAnchor::BottomRight,
                172.0,
                22.0,
                48.0,
                48.0,
                WidgetShape::Rounded,
                i32::from(b'E'),
                TriggerMode::TapDown,
                false,
            ),
            button(
                "drop",
                if zh { "丢" } else { "Drop" },
                if zh { "丢弃物品" } else { "Drop item" },
                WidgetAnchor::BottomRight,
                172.0,
                80.0,
                44.0,
                44.0,
                WidgetShape::Rounded,
                i32::from(b'Q'),
                TriggerMode::TapDown,
                false,
            ),
            button(
                "offhand",
                if zh { "副" } else { "Swap" },
                if zh { "切换副手" } else { "Swap offhand" },
                WidgetAnchor::BottomRight,
                156.0,
                134.0,
                44.0,
                44.0,
                WidgetShape::Rounded,
                i32::from(b'F'),
                TriggerMode::TapDown,
                false,
            ),
            button(
                "perspective",
                "F5",
                if zh {
                    "切换视角"
                } else {
                    "Toggle perspective"
                },
                WidgetAnchor::TopRight,
                124.0,
                12.0,
                44.0,
                36.0,
                WidgetShape::Rounded,
                KEY_F5,
                TriggerMode::TapDown,
                false,
            ),
        ],
        PresetKind::FourFinger => vec![
            TouchWidget {
                id: "move-joystick".into(),
                kind: WidgetKind::Joystick,
                visibility: WidgetVisibility::InGame,
                anchor: WidgetAnchor::BottomLeft,
                x: 24.0,
                y: 22.0,
                width: 128.0,
                height: 128.0,
                hitbox_pad: 12.0,
                opacity: 0.72,
                shape: WidgetShape::Circle,
                label: if zh { "移动" } else { "Move" }.into(),
                description: if zh {
                    "固定虚拟摇杆"
                } else {
                    "Fixed virtual joystick"
                }
                .into(),
                floating: false,
                sprint_lock: true,
                deadzone: 0.18,
                sprint_binding: KEY_LEFT_CONTROL,
                ..TouchWidget::default()
            },
            button(
                "attack",
                if zh { "挖" } else { "Dig" },
                if zh {
                    "左上食指攻击或挖掘"
                } else {
                    "Top-left attack or mine"
                },
                WidgetAnchor::TopLeft,
                22.0,
                54.0,
                62.0,
                62.0,
                WidgetShape::Circle,
                BINDING_MOUSE_LEFT,
                TriggerMode::Hold,
                false,
            ),
            button(
                "use",
                if zh { "放" } else { "Use" },
                if zh {
                    "左上食指放置或使用"
                } else {
                    "Top-left place or use"
                },
                WidgetAnchor::TopLeft,
                96.0,
                54.0,
                56.0,
                56.0,
                WidgetShape::Circle,
                BINDING_MOUSE_RIGHT,
                TriggerMode::Hold,
                false,
            ),
            button(
                "jump",
                if zh { "跳" } else { "Jump" },
                if zh {
                    "右上食指跳跃"
                } else {
                    "Top-right jump"
                },
                WidgetAnchor::TopRight,
                22.0,
                60.0,
                58.0,
                58.0,
                WidgetShape::Circle,
                KEY_SPACE,
                TriggerMode::Hold,
                true,
            ),
            button(
                "sneak",
                if zh { "蹲" } else { "Sneak" },
                if zh {
                    "右上食指潜行切换"
                } else {
                    "Top-right toggle sneak"
                },
                WidgetAnchor::TopRight,
                92.0,
                60.0,
                50.0,
                50.0,
                WidgetShape::Circle,
                KEY_LEFT_SHIFT,
                TriggerMode::Toggle,
                false,
            ),
            button(
                "inventory",
                if zh { "包" } else { "Bag" },
                if zh { "打开背包" } else { "Inventory" },
                WidgetAnchor::BottomRight,
                22.0,
                22.0,
                50.0,
                50.0,
                WidgetShape::Rounded,
                i32::from(b'E'),
                TriggerMode::TapDown,
                false,
            ),
            button(
                "drop",
                if zh { "丢" } else { "Drop" },
                if zh { "丢弃物品" } else { "Drop item" },
                WidgetAnchor::BottomRight,
                82.0,
                22.0,
                44.0,
                44.0,
                WidgetShape::Rounded,
                i32::from(b'Q'),
                TriggerMode::TapDown,
                false,
            ),
            button(
                "offhand",
                if zh { "副" } else { "Swap" },
                if zh { "切换副手" } else { "Swap offhand" },
                WidgetAnchor::BottomRight,
                136.0,
                22.0,
                44.0,
                44.0,
                WidgetShape::Rounded,
                i32::from(b'F'),
                TriggerMode::TapDown,
                false,
            ),
            button(
                "perspective",
                "F5",
                if zh {
                    "切换视角"
                } else {
                    "Toggle perspective"
                },
                WidgetAnchor::TopRight,
                124.0,
                12.0,
                44.0,
                36.0,
                WidgetShape::Rounded,
                KEY_F5,
                TriggerMode::TapDown,
                false,
            ),
        ],
        PresetKind::ClassicDpad => {
            let dpad = |id: &str, label: &str, desc: &str, x: f32, y: f32, key: u8| {
                let mut w = button(
                    id,
                    label,
                    desc,
                    WidgetAnchor::BottomLeft,
                    x,
                    y,
                    50.0,
                    50.0,
                    WidgetShape::Rounded,
                    i32::from(key),
                    TriggerMode::Hold,
                    false,
                );
                w.swipe_through = true;
                w.hitbox_pad = 8.0;
                w
            };
            vec![
                dpad(
                    "move-w",
                    "W",
                    if zh { "前进" } else { "Forward" },
                    70.0,
                    74.0,
                    b'W',
                ),
                dpad(
                    "move-a",
                    "A",
                    if zh { "向左" } else { "Left" },
                    16.0,
                    20.0,
                    b'A',
                ),
                dpad(
                    "move-s",
                    "S",
                    if zh { "后退" } else { "Backward" },
                    70.0,
                    20.0,
                    b'S',
                ),
                dpad(
                    "move-d",
                    "D",
                    if zh { "向右" } else { "Right" },
                    124.0,
                    20.0,
                    b'D',
                ),
                button(
                    "sprint",
                    if zh { "跑" } else { "Run" },
                    if zh { "疾跑切换" } else { "Toggle sprint" },
                    WidgetAnchor::BottomLeft,
                    70.0,
                    132.0,
                    46.0,
                    38.0,
                    WidgetShape::Rounded,
                    KEY_LEFT_CONTROL,
                    TriggerMode::Toggle,
                    false,
                ),
                button(
                    "attack",
                    if zh { "挖" } else { "Dig" },
                    if zh {
                        "攻击或挖掘（拖动可转视角）"
                    } else {
                        "Attack or mine (drag to look)"
                    },
                    WidgetAnchor::BottomRight,
                    82.0,
                    20.0,
                    58.0,
                    58.0,
                    WidgetShape::Circle,
                    BINDING_MOUSE_LEFT,
                    TriggerMode::Hold,
                    true,
                ),
                button(
                    "use",
                    if zh { "放" } else { "Use" },
                    if zh {
                        "放置或使用（拖动可转视角）"
                    } else {
                        "Place or use (drag to look)"
                    },
                    WidgetAnchor::BottomRight,
                    16.0,
                    20.0,
                    58.0,
                    58.0,
                    WidgetShape::Circle,
                    BINDING_MOUSE_RIGHT,
                    TriggerMode::Hold,
                    true,
                ),
                button(
                    "jump",
                    if zh { "跳" } else { "Jump" },
                    if zh {
                        "跳跃（拖动可转视角）"
                    } else {
                        "Jump (drag to look)"
                    },
                    WidgetAnchor::BottomRight,
                    16.0,
                    88.0,
                    54.0,
                    54.0,
                    WidgetShape::Circle,
                    KEY_SPACE,
                    TriggerMode::Hold,
                    true,
                ),
                button(
                    "sneak",
                    if zh { "蹲" } else { "Sneak" },
                    if zh { "潜行切换" } else { "Toggle sneak" },
                    WidgetAnchor::BottomRight,
                    82.0,
                    88.0,
                    48.0,
                    48.0,
                    WidgetShape::Circle,
                    KEY_LEFT_SHIFT,
                    TriggerMode::Toggle,
                    false,
                ),
                button(
                    "inventory",
                    if zh { "包" } else { "Bag" },
                    if zh { "打开背包" } else { "Inventory" },
                    WidgetAnchor::BottomRight,
                    148.0,
                    20.0,
                    48.0,
                    48.0,
                    WidgetShape::Rounded,
                    i32::from(b'E'),
                    TriggerMode::TapDown,
                    false,
                ),
            ]
        }
    };

    widgets.extend(menu_assist_widgets(zh));

    let (id, name) = match preset {
        PresetKind::TwoFinger => ("two-finger", if zh { "经典二指" } else { "Two-Finger" }),
        PresetKind::FourFinger => (
            "four-finger",
            if zh { "四指爪" } else { "Four-Finger Claw" },
        ),
        PresetKind::ClassicDpad => (
            "classic-dpad",
            if zh { "滑切十字键" } else { "Swipe D-Pad" },
        ),
        PresetKind::Custom => ("custom", if zh { "自定义方案" } else { "Custom" }),
    };

    TouchProfile {
        id: id.into(),
        name: name.into(),
        preset,
        settings_button: None,
        input_button: None,
        look: TouchLookSettings::default(),
        widgets,
    }
}
