# Lua 原生模块

BambooLauncher 嵌入 PUC Lua 5.5.1。脚本通过 `require("bamboo.<模块名>")` 调用 Core
原生接口。脚本作者决定怎样组织 `main.lua`、怎样组合界面以及怎样展示任务。Core 提供
业务命令、结果和可读取的绑定，界面宿主管理窗口、布局、样式、动效和刷新节奏。

## 运行脚本

先[准备上游依赖](../../docs/README.md#上游依赖补丁)，再在仓库根目录用桌面启动器运行[组合示例](../examples/lua/main.lua)。

```sh
cargo run --profile fast --locked -p bamboo-launcher -- --run-lua core/examples/lua/main.lua
```

示例输出平台、离线账户 UUID、默认完整性检查选项和可用加载器列表。把路径换成自己的
`main.lua` 即可运行脚本。解析或执行失败时，进程输出错误并以非零状态退出。

桌面命令行入口面向显式运行的可信 Lua 源码。运行环境开放基础库、协程、表、字符串、
数学与 UTF-8。此入口的 `require` 通过宿主预加载查找模块。自建 Lua 宿主可另行配置
自己的模块加载方式。

桌面脚本可通过单独的图形入口加载 `bamboo.ui`，组合原生 widget 并绑定 Core 任务。
[Lua 基础 Widget](../../ui/docs/lua-widgets.md)

## 模块清单

表中的查询、下载与安装任务可以使用[通用任务接口](#任务与数据绑定)。后台函数即时返回
任务对象，完成后的数据从 `task.result` 或 `task:wait()` 获取。

| 模块 | 当前接口 |
| --- | --- |
| `bamboo.platform` | `os`、`arch`、`data_directory` |
| `bamboo.downloader` | `download(request)` 返回文件下载任务 |
| `bamboo.minecraft` | `versions({source})`、`required_java({version, source})`、`install({version, loader, source, java})` 返回任务。`has_version(id)` 和 `is_april_version(id)` 直接返回布尔值 |
| `bamboo.loaders` | `available` 是可用加载器数组。`builds({game, loader, source})` 返回查询任务 |
| `bamboo.java` | 桌面提供 `distributions`、`supported_majors(distribution)`，以及后台操作 `discover()`、`releases({distribution, major})`、`install(release)`、`add_custom(path)`、`set_enabled(path, enabled)` 和 `remove(path)` |
| `bamboo.modrinth` | `page_size`，以及后台查询 `search(filters)`、`versions({kind, project, game, loader})`、`game_versions()`、`pack_game_versions({loader, candidates, initial})`、`format_supported_versions({versions})`、`check_mod_update({instance, game, loader, filename})` |
| `bamboo.curseforge` | `page_size`、`available()`，以及后台查询 `categories(kind)`、`search(filters)` 和 `versions({kind, project, game, loader})` |
| `bamboo.installation` | [模组、内容、世界、整合包和迁移的准备任务](#安装准备与整合包) |
| `bamboo.migration` | `discover(path)` 和 `inspect_pack(path)` 返回查询任务。`has_level_file(path)` 直接返回布尔值 |
| `bamboo.packs` | `scan_export({name, game, loader, build, directory, content})`、`update_catalog(record)`、`preview_update({current, old_version, directory, target})` 和 `prepare_update(plan, {source, java})` 返回任务 |
| `bamboo.settings` | `defaults()`、`resolve(instance, global_game)`、`location(isolation, loader)`、`memory()` 和 `jvm_arguments(text)` 直接返回数据 |
| `bamboo.launch` | `start(request)` 返回启动对象。`log_path(instance)` 直接返回路径。桌面另有后台查询 `host_options()` 和 `check_game_idle(instance)`。Linux 还提供 `vulkan_drivers(paths)` |
| `bamboo.accounts` | `offline(name)` 返回离线账户的 `name` 和 `uuid`。`offline_name_error(name)` 返回校验错误或 `nil` |
| `bamboo.i18n` | `current()`、`resolve(preference)` 和 `text(message)`。语言偏好使用 `auto`、`zh-CN` 与 `en-US` |
| `bamboo.images` | `thumbnail_png(bytes, width, height)` 以 Lua 二进制字符串读写图片，宽高各为 1 至 2048 像素。图片无法解码时返回 `nil` |

在已初始化的 Android 宿主中，`bamboo.java` 提供 `bundled_versions`、`discover()`、
`recommended_major(required)`，以及按 Java 主版本调用的 `install(major)` 和
`remove(major)`。Android 安装和整合包请求省去桌面的 `java` 选项。

加载器和下载源沿用 Core 枚举值，例如 `Fabric`、`Vanilla` 和 `official`。
`minecraft.versions()` 使用默认下载源。安装或查询 Java 要求时，可以直接传入目录
查询所得的 `version` 表。安装指定的加载器时，`loader` 使用
`{loader = "Fabric", build = "...", java = ...}`。

## 任务与数据绑定

| 字段或方法 | 用途 |
| --- | --- |
| `task.state` | 当前状态为 `running`、`paused`、`cancelling`、`completed`、`cancelled` 或 `failed` |
| `task.progress:get()` | 读取 0 到 1 的当前进度。缺少可计算的总量时返回 `nil` |
| `task.bytes`、`task.total_bytes` | 以字节计量。总量未知时 `total_bytes` 为 `nil` |
| `task:snapshot()` | 一次读取阶段、当前文件、字节数、文件数及适用的整合包运行时信息。快照里的未知总计为 0 |
| `task.result`、`task.error` | 返回结果或错误说明。无返回值的任务也能成功，完成与否以 `state` 为准 |
| `task:pause()`、`task:resume()`、`task:cancel()` | 请求控制任务，返回是否接受当前状态下的操作。生效时机由底层任务决定 |
| `task:wait()` | 阻塞至任务结束。成功返回结果，失败或取消时抛出 Lua 错误。等待前应继续已暂停的任务 |

`task.progress` 是同一个原生绑定对象，可保留引用交给自己的界面库。宿主刷新组件时调用
`get()`，即可读取当时的值。普通数值和 `snapshot()` 是一次读取的结果。界面事件循环
可使用 `state`、`result`、`error` 和绑定对象读取变化，命令行脚本可使用 `wait()`。

任务对象和绑定共同持有原生任务。界面上的多个控件可以共用同一个绑定对象。
需要读取结果时保留任务引用。Lua 回收任务和绑定后，原生句柄随之释放。此处的任务在
当前进程中运行。

## 下载文件

`bamboo.downloader.download(request)` 接收 `url`、`filename`、`sha1` 和 `size`。
`url` 使用无用户名和密码的 HTTPS 地址，`filename` 为单个文件名，`sha1` 为 40 位十六
进制摘要，`size` 是预期字节数，范围为 1 字节至 512 MiB。Core 完成长度和哈希校验后
发布文件。桌面脚本入口将输出保存到 `bamboo.platform.data_directory` 下的
`lua-downloads/`，成功的
`task.result` 和 `task:wait()` 都可以取得文件路径。

```lua
local download = require("bamboo.downloader").download

local function start_file(request)
    local a = download(request)
    local value = a.progress
    return a, value
end
```

调用方把已有的下载元数据交给 `start_file`。需要显示进度时，将返回的 `value` 交给
界面库，由它在刷新时调用 `value:get()`。如需在命令行取得最终路径，对返回的任务调用
`a:wait()`。

## 资源查询

`search(filters)` 的 `kind` 支持 `mod`、`modpack`、`resource_pack`、`shader`、
`data_pack` 以及 CurseForge 的 `world`。其他筛选项包括 `query`、`game`、`loader`、
`category`、`sort` 和从 0 开始的 `offset`。Modrinth 使用字符串分类和排序键，默认排序
为 `relevance`。CurseForge 使用数字分类 ID 和排序代码。

Modrinth 的搜索结果为 `{hits, total_hits}`，查询版本时使用字符串项目 ID。
CurseForge 的搜索结果为 `{projects, total}`，查询版本时使用数字项目 ID。两者的
`versions(...)` 均返回发行版本数组。安装准备接口接收该数组里的版本记录。

CurseForge 客户端使用宿主进程环境中的 `CURSEFORGE_API_KEY`，也可连接仓库的本地预览源。
[CurseForge 开发预览](README.md#curseforge-开发预览)

## 安装准备与整合包

`bamboo.installation` 的准备操作复用 Core 检查和传输。每项操作返回后台任务，完成后
得到带有 `kind`、`directory` 和 `info` 的原生结果对象。

| 操作 | 请求 |
| --- | --- |
| `prepare_mod` | `{directory, game, loader, title, version, installed}` |
| `prepare_mod_updates` | `{directory, game, loader, inputs}`。每项 `inputs` 包含 `installed`、`checked` 和 `selected` |
| `prepare_content` | `{directory, kind, world, cached_file, game, title, version}` |
| `prepare_world` | `{instance, source = {path = ...}}` |
| `prepare_local_mods` | `{directory, loader, files = {{path = ...}}}` |
| `prepare_curseforge_resource` | `{target, directory, project, title, game, release}`。例如材质包目标使用 `{Content = {kind = "resource_pack"}}` |
| `prepare_modrinth_pack` | `{source, target = {isolation, java, title, icon_url, version}}` |
| `prepare_curseforge_pack` | `{source, target = {isolation, java, project, title, release, game, loader}}` |
| `prepare_local_pack` | `{source, target}`，`target` 取自 `bamboo.migration.inspect_pack(path)` 的结果 |
| `prepare_migration` | `{source, target}`，`target` 取自 `bamboo.migration.discover(path)` 结果的 `profiles` 数组 |

这里的 `directory` 使用现有实例目录。没有对应项时省去可选字段，例如
`world`、`cached_file` 和 `icon_url`。未指定下载源时使用默认源。CurseForge
操作由原生模块取得已配置的客户端。

暂存结果拥有自己的临时目录。使用暂存路径期间应保留任务或原生结果对象。
`info` 提供与 `kind` 对应的记录，例如模组数组、资源包记录或存档路径。之后的实例登记
和内容发布由宿主事务负责。

`bamboo.packs.scan_export(...)` 的任务结果是拥有 `files` 等字段的导出计划。
`plan:write(directory, saves, local_files)` 返回后台导出任务，任务结果是整合包路径。
更新预览的任务结果包含可读的 `review`。
`plan:changes(game_directory, selected_conflicts)` 根据从 1 开始的冲突索引给出文件变更。
`prepare_update(plan, {source, java})` 准备更新文件，宿主随后按核对结果发布。

## 启动游戏

`bamboo.launch.start(request)` 使用 Core 的启动请求。请求提供数据目录、实例目录、
内容目录、版本、加载器、游戏选项及账户。选项可用 `bamboo.settings.resolve` 生成，
离线账户可以用 `bamboo.accounts.offline` 取得。完整字段见
[Core 启动请求](../../crates/launch/src/minecraft/launch.rs)。

启动对象通过 `:next_event()` 逐个提供带 `kind` 的事件。事件队列暂无数据时返回 `nil`，
`finished` 或 `cancelled` 表示流程结束。`:java_progress()` 和 `:loader_processor()`
提供准备阶段的细节。`:cancel()` 在游戏进程交接前尝试取消启动。

## 嵌入 Lua 宿主

在自建宿主的 `mlua::Lua` 状态启用 package 库后，调用
`bamboo_core::scripting::register_core_modules(lua, data_directory)` 注册原生模块。
脚本随后可按需 `require`。只需要下载能力时可调用
`register_downloader(lua, destination_directory)`，其参数直接指定下载根目录。

Core 任务继续在 Rust 工作线程运行。宿主拥有 Lua 状态和窗口生命周期，可独立注册窗口
打开、关闭等能力供脚本使用。脚本通过模块函数和原生对象组合行为，界面、布局和动画
由宿主及脚本选用的界面库决定。 [注册入口](../../crates/scripting/src/scripting.rs)
