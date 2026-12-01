# Lua 主题

Lua 布局通过 `require("bamboo.ui").setTheme({ ... })` 设置自身配色。
[运行时配色接口](lua-widgets.md#运行时配色)

## 编写自己的主题

布局可以用 `require` 读取独立的主题模块，再按布局当前外观调用 `setTheme`。
[Moonlight 示例](../examples/lua/moonlight-theme.lua) 返回包含 `name`、`dark` 和 `light` 的表。
深浅两套配色按角色覆盖，省略的角色从对应的竹色主题继承。

Moonlight 的暗色从低饱和蓝灰画布开始，控件表面和浮层逐级提亮。弱化普通分隔线，
用较清楚的边框标出输入和可操作控件，浅蓝留给选中、进度和键盘焦点。
[Material 3 色彩角色](https://m3.material.io/styles/color/the-color-system/) - [Apple 暗色模式](https://developer.apple.com/design/human-interface-guidelines/dark-mode)

```lua
return {
    name = "Moonlight Accent",
    dark = {
        accent = "#B0C9F5",
        accent_hover = "#C0D6FC",
        accent_pressed = "#A5BEEC",
        on_accent = "#212B3C",
        focus_ring = "#BDD3FA",
    },
    light = {
        accent = "#344E90",
        accent_hover = "#2A417C",
        accent_pressed = "#213462",
        on_accent = "#FFFFFF",
        focus_ring = "#3B5696",
    },
}
```

颜色使用 `#RRGGBB`。`scrim` 和 `shadow` 使用带透明度的 `#RRGGBBAA`。
主题模块可使用局部变量和表表达式。布局将当前配色表传给 `setTheme`。

| 用途 | 可覆盖的角色 |
| --- | --- |
| 背景 | `canvas`、`surface`、`surface_raised`、`surface_hover`、`surface_pressed`、`surface_selected`、`surface_disabled` |
| 文字和边框 | `text`、`text_muted`、`text_disabled`、`on_selected`、`border`、`border_control` |
| 强调与焦点 | `accent`、`accent_hover`、`accent_pressed`、`on_accent`、`focus_ring` |
| 状态 | `success`、`info`、`warning`、`warning_fill`、`warning_fill_hover`、`warning_fill_pressed`、`on_warning`、`danger`、`danger_hover`、`danger_pressed`、`on_danger` |
| 进度和浮层 | `memory_used`、`memory_allocated`、`scrim`、`shadow` |

同时修改背景和文字时，可在布局或组件的实际运行界面检查对应深浅配色中的普通、禁用、
悬停和聚焦状态。[默认颜色与对比度规则](../assets/design/tokens.toml)

`surface_selected` 与 `on_selected` 搭配。旧主题只覆盖 `surface_selected` 或
`accent` 时，选中前景继续取主题解析后的 `accent`。
