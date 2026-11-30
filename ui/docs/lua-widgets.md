# Lua 基础 Widget

桌面脚本可通过 `require("bamboo.ui")` 创建独立 GPUI 窗口。Lua 决定控件顺序、
布局、颜色和尺寸，Rust 提供原生渲染、输入和事件。BambooLauncher 的默认界面继续由
Rust 构建。桌面脚本可同时使用 `bamboo.*` 的 Core 模块。
[Lua 原生模块](../../core/docs/lua-modules.md)

## 运行示例

在仓库根目录运行。示例包含可以编辑的名称、进度预览和暂停选择框。

```sh
cargo run --locked -p bamboo-launcher -- --run-lua-ui ui/examples/lua/widgets.lua
```

入口执行脚本并打开它返回的窗口。这个版本支持桌面单窗口，脚本需由用户显式运行。
脚本的 `require` 查找宿主预加载的模块。`bamboo.platform.os` 和 `arch`
可用于按平台选择布局。

## 构建界面

| 函数 | 参数与行为 |
| --- | --- |
| `ui.window(options, child)` | 构造入口脚本返回的窗口。可选 `title`、`width`、`height` 和 `theme`。默认 640 × 480 和 `dark`，另可选 `light`。 |
| `ui.close()` | 在事件回调中请求关闭脚本窗口。 |
| `ui.row(children, style)` | 横向排列控件，`children` 为从 1 开始且连续的 Lua 数组。 |
| `ui.column(children, style)` | 纵向排列控件。 |
| `ui.box(child, style)` | 给单个控件加外框或留白。`child` 可为 `nil`，用于占位或分隔线。 |
| `ui.text(value, style)` | 显示 UTF-8 文本。`value` 可绑定。 |
| `ui.button(label, on_click, options)` | 点击、Enter 或 Space 调用 `on_click()`。`label` 和 `disabled` 可绑定。可选 `hover`、`pressed` 背景色与 `style`。 |
| `ui.input(options)` | 单行输入。提供 `label` 作为无障碍名称。可选 `value`、`placeholder`、`readonly`、`on_change(text)` 和 `style`。 |
| `ui.checkbox(label, options)` | 勾选变化后调用 `on_change(checked)`。可选 `checked`、`disabled` 和 `style`。`disabled` 可绑定。 |
| `ui.progress(value, options)` | 显示 0 到 1 的进度。数值自动限制在该范围内，`nil` 显示等待指示器。`value` 可绑定。可选无障碍名称 `label`、进度填充色 `fill` 和 `style`。 |

窗口里的内容超出高度时可纵向滚动。控件树在脚本启动时创建。绑定更新保留控件的焦点
和输入状态，内部标识由宿主分配。脚本用 Lua 变量持有状态引用。

### 样式属性

样式表可省略，数值使用 GPUI 逻辑像素。控件继承窗口的默认前景和字级，可按需覆盖。

| 作用 | 字段 |
| --- | --- |
| 尺寸 | `width`、`height` 接受数字或 `"fill"`。四个最小和最大尺寸 `min_width`、`min_height`、`max_width`、`max_height` 接受数字。 |
| 间距 | `padding`、`padding_x`、`padding_y`、`gap`。水平或垂直字段覆盖对应方向上的通用内边距。 |
| 布局 | `align` 接受 `start`、`center`、`end`、`stretch`。`justify` 接受 `start`、`center`、`end`、`between`。`wrap` 和 `grow` 为布尔值。 |
| 表面 | `background`、`foreground`、`border_color`、`border_width`、`radius`。颜色使用 `#RRGGBB` 或 `#RRGGBBAA`。 |
| 字体 | `font_size`、`line_height`、`font_weight`。字重接受 `normal`、`medium`、`semibold`、`bold`。 |

## 绑定值和交互

`ui.state(initial)` 返回一个原生对象，通过 `:get()` 和 `:set(value)` 读取
和修改。值可以是布尔值、有限数值、UTF-8 字符串或 `nil`。输入框的 `value`
和复选框的 `checked` 可以直接接收这个对象。控件先写入新值，再调用 Lua 回调。
脚本通过 `:set()` 同步控件时，宿主直接设置控件的值，省去重复触发用户事件。

```lua
local ui = require("bamboo.ui")
local name = ui.state("竹林生存")

return ui.window({title = "实例工具"}, ui.column({
    ui.input({label = "实例名称", value = name}),
    ui.text(name),
    ui.button("重置", function() name:set("竹林生存") end),
}, {padding = 20, gap = 10}))
```

标注可绑定的字段也可接收返回对应类型的 Lua 函数，或提供 `:get()` 的原生对象。
例如启动一个带校验元数据的下载后，将它的进度直接交给进度条。

```lua
local ui = require("bamboo.ui")
local downloader = require("bamboo.downloader")

local function download_view(request)
    local task = downloader.download(request)
    return ui.column({
        ui.text(function() return task.state end),
        ui.progress(task.progress, {label = "下载进度"}),
        ui.button("取消", function() task:cancel() end, {
            disabled = function()
                local state = task.state
                return state ~= "running" and state ~= "paused"
            end,
        }),
    }, {gap = 8})
end
```

宿主在交互后刷新绑定。含原生只读绑定或 Lua getter 的窗口每约 100 ms 采样一次，
值变化才请求重绘。getter 应快速返回，Core 后台任务通过它们原有的状态和绑定更新界面。
Lua 回调和绑定发生运行时错误时，宿主会在窗口和标准错误流显示具体错误。
