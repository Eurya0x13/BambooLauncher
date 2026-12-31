//! GLFW and mouse bindings shared by the layout editor and the Android gamepad.
use crate::{design_system::Choice, i18n::Locale};
use bamboo_core::touch_controls::{
    BINDING_MOUSE_LEFT, BINDING_MOUSE_MIDDLE, BINDING_MOUSE_RIGHT, KEY_ESCAPE, KEY_F1, KEY_F3,
    KEY_F5, KEY_LEFT_CONTROL, KEY_LEFT_SHIFT, KEY_SPACE, KEY_TAB, TouchWidget,
};

pub(crate) fn keys() -> [(i32, &'static str, &'static str); 30] {
    [
        (BINDING_MOUSE_LEFT, tr!("鼠标左键（挖掘/攻击）"), "挖"),
        (BINDING_MOUSE_RIGHT, tr!("鼠标右键（放置/使用）"), "放"),
        (BINDING_MOUSE_MIDDLE, tr!("鼠标中键（选取方块）"), "取"),
        (KEY_SPACE, tr!("空格（跳跃）"), "跳"),
        (KEY_LEFT_SHIFT, tr!("Left Shift（潜行/快捷转移）"), "蹲"),
        (KEY_LEFT_CONTROL, tr!("Left Ctrl（疾跑）"), "跑"),
        (b'E' as i32, tr!("E（背包）"), "包"),
        (b'Q' as i32, tr!("Q（丢弃）"), "丢"),
        (b'F' as i32, tr!("F（副手切换）"), "副"),
        (b'W' as i32, tr!("W（前进）"), "W"),
        (b'A' as i32, tr!("A（向左）"), "A"),
        (b'S' as i32, tr!("S（后退）"), "S"),
        (b'D' as i32, tr!("D（向右）"), "D"),
        (KEY_ESCAPE, tr!("Esc（菜单/返回）"), "Esc"),
        (KEY_TAB, tr!("Tab（玩家列表）"), "Tab"),
        (b'T' as i32, tr!("T（聊天）"), "聊"),
        (b'C' as i32, tr!("C（缩放/自定义）"), "C"),
        (b'R' as i32, tr!("R（自定义）"), "R"),
        (KEY_F1, tr!("F1（隐藏 HUD）"), "F1"),
        (KEY_F3, tr!("F3（调试信息）"), "F3"),
        (KEY_F5, tr!("F5（切换视角）"), "F5"),
        (b'1' as i32, tr!("快捷栏 1"), "1"),
        (b'2' as i32, tr!("快捷栏 2"), "2"),
        (b'3' as i32, tr!("快捷栏 3"), "3"),
        (b'4' as i32, tr!("快捷栏 4"), "4"),
        (b'5' as i32, tr!("快捷栏 5"), "5"),
        (b'6' as i32, tr!("快捷栏 6"), "6"),
        (b'7' as i32, tr!("快捷栏 7"), "7"),
        (b'8' as i32, tr!("快捷栏 8"), "8"),
        (b'9' as i32, tr!("快捷栏 9"), "9"),
    ]
}

pub(crate) fn choices() -> Vec<Choice<i32>> {
    keys()
        .into_iter()
        .map(|(code, label, _)| Choice::new(code, label))
        .collect()
}

pub(crate) fn name(code: i32) -> String {
    if let Some((_, label, _)) = keys().into_iter().find(|k| k.0 == code) {
        return label.into();
    }
    if let Ok(c) = u8::try_from(code)
        && (c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return char::from(c).to_string();
    }
    if (KEY_F1..KEY_F1 + 12).contains(&code) {
        return format!("F{}", code - KEY_F1 + 1);
    }
    tr!("无绑定").into()
}

pub(crate) fn bind(widget: &mut TouchWidget, code: i32) {
    let Some((_, label, short)) = keys().into_iter().find(|k| k.0 == code) else {
        return;
    };
    if widget.binding == code {
        return;
    }
    widget.binding = code;
    // Android's String.length counts UTF-16 code units, including surrogate pairs.
    if widget.label.encode_utf16().count() <= 3 {
        let value = match Locale::current() {
            Locale::Chinese => short,
            Locale::English => label.split_whitespace().next().unwrap_or(short),
        };
        widget.label = value.to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_bindings_are_unique_and_keep_long_custom_labels() {
        let mut widget = TouchWidget::default();
        let mut seen = std::collections::HashSet::new();
        for (code, name, _) in keys() {
            assert!(seen.insert(code));
            bind(&mut widget, code);
            assert_eq!(widget.binding, code);
            assert_eq!(super::name(code), name);
            assert!(!widget.label.is_empty());
        }
        widget.label = "左侧攻击".into();
        bind(&mut widget, BINDING_MOUSE_LEFT);
        assert_eq!(widget.label, "左侧攻击");
        assert_eq!(name(KEY_F1 + 11), "F12");
    }
}
