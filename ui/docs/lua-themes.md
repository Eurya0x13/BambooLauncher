# Lua 主题

在 BambooLauncher 的「设置 → 外观 → 导入 Lua 主题」选取
[Moonlight 示例](../examples/lua/moonlight-theme.lua)，即可替换启动器的颜色。
侧栏、背景、按钮、输入框、下拉菜单和进度等都从同一套调色板取色。
外观仍可选择深色、浅色或跟随系统，对应主题中的同名配色。

导入时保存一份主题配色，重启后继续使用。修改源文件后重新导入即可更新。
「恢复竹色主题」会切回内置配色。导入失败时仍使用上一次成功导入的主题。

Lua 脚本窗口可用 `require("bamboo.ui").setTheme({ ... })` 在运行时应用以下颜色角色。
[运行时配色接口](lua-widgets.md#运行时配色)

## 编写自己的主题

文件返回包含 `name`、`dark` 和 `light` 的表。`name` 会显示在外观设置中。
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
Lua 主题在独立环境中求值，可使用局部变量和表表达式。宿主读取返回的配色后完成导入。

| 用途 | 可覆盖的角色 |
| --- | --- |
| 背景 | `canvas`、`surface`、`surface_raised`、`surface_hover`、`surface_pressed`、`surface_selected`、`surface_disabled` |
| 文字和边框 | `text`、`text_muted`、`text_disabled`、`on_selected`、`border`、`border_control` |
| 强调与焦点 | `accent`、`accent_hover`、`accent_pressed`、`on_accent`、`focus_ring` |
| 状态 | `success`、`info`、`warning`、`warning_fill`、`warning_fill_hover`、`warning_fill_pressed`、`on_warning`、`danger`、`danger_hover`、`danger_pressed`、`on_danger` |
| 进度和浮层 | `memory_used`、`memory_allocated`、`scrim`、`shadow` |

同时修改背景和文字时，可在「外观 → 组件预览」检查对应深浅配色中的普通、禁用、
悬停和聚焦状态。[默认颜色与对比度规则](../assets/design/tokens.toml)

`surface_selected` 与 `on_selected` 搭配。旧主题只覆盖 `surface_selected` 或
`accent` 时，选中前景继续取主题解析后的 `accent`。
