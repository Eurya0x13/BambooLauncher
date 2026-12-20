# BambooLauncher 开发文档

本手册面向维护启动器的开发者，覆盖子系统接口、平台构建和回归入口。

## 子系统

- [核心库](../core/docs/README.md)维护实例、版本、下载、Java 运行时和启动请求。
- [Lua 原生模块](../core/docs/lua-modules.md)介绍脚本入口、Core 接口和任务绑定。
- [Lua 基础 Widget](../ui/docs/lua-widgets.md)介绍桌面脚本窗口、控件及样式。
- [Lua 主题](../ui/docs/lua-themes.md)介绍启动器配色导入、颜色角色和示例。
- [界面库](../ui/docs/DESIGN_SYSTEM.md)维护 GPUI 组件、资源、页面流程和平台验收。[界面预览](../ui/docs/previews/README.md)收录桌面实拍与动效对照。
- [Android 宿主](../android/docs/README.md)维护 APK 装配、Java 入口和 C/C++ 游戏宿主。
- [功能待办](TODO.md)记录目前缺少的启动器能力。

桌面入口调用 `bamboo_ui`，界面库依赖 `bamboo-core`。Android 启动入口装配同一份
界面库和核心库，并注册应用目录、资源与游戏启动回调。

## Rust 模块与增量编译

[根清单](../Cargo.toml)统一维护版本、依赖和构建配置。`core` 保留对外接口，
`ui` 负责入口、窗口和跨页面操作。内部库按功能放在 [crates](../crates/)。
开发时从改动的包开始检查，合入前再验证完整入口。

| 改动位置 | 局部验证 |
| --- | --- |
| 下载器 | `cargo test --profile fast -p bamboo-download` |
| 加载器 | `cargo test --profile fast -p bamboo-loaders` |
| 通用控件和布局 | `cargo test --profile fast -p bamboo-design` |
| 账户页 | `cargo check --profile fast -p bamboo-ui-accounts` |
| Java 列表 | `cargo check --profile fast -p bamboo-ui-java` |

先构建一次桌面入口，改动后再运行同一条命令。Cargo 会显示重新编译的包。
用 `cargo tree -i bamboo-ui-model --workspace` 查看共享模型的调用方。
共享类型、特性组合或构建参数发生变化时，多个下游包可能重新编译。
最终可执行文件仍需链接。桌面和 Android 使用各自的目标产物。

## 构建与回归

在仓库根目录执行所需命令。

```sh
cargo build --profile fast -p bamboo-launcher
cargo build-platform android target/android-validation
cargo test --profile fast --workspace --locked
bash scripts/core/test.sh --locked
python3 scripts/ui/check_theme.py
bash scripts/android/check-pacing.sh
```

`desktop` 接收常规 Cargo 构建参数。Android 验证目录的前置条件、APK 位置和
真机回归入口见 [Android 开发文档](../android/docs/README.md#构建验证-apk)。

## 源码和生成文件

`scripts/{core,ui,android}/` 存放构建、回归与采集入口。
`test/{core,ui,android}/` 存放用例、辅助源码和固定输入。
Cargo、CMake 等构建描述随所属模块维护。

生成的编译产物和本地验证资料位于 `target/`。清理编译缓存时选择具体构建目录。
签名材料、已签名制品、采集证据、复现输入、存档和历史归档各有独立用途。

维护文档时遵循 [开发文档写作规范](documentation.md)。
