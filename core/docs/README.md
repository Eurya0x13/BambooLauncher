# 共享核心库

`bamboo-core` 提供 Minecraft 实例准备、版本与加载器查询、下载安装、内容校验、
Java 运行时选择及游戏启动。业务接口可在桌面主机上独立执行和测试。

实现分布在 [工作区内部库](../../crates/)，`core/src/lib.rs` 保留对外路径。
首次检出或清理缓存后先[准备上游依赖](../../docs/README.md#上游依赖补丁)。
修改单个模块时可直接测试对应包，例如 `cargo test --profile fast -p bamboo-loaders`。
运行 `bash scripts/core/test.sh --locked` 可覆盖核心库及各业务包。

## API 边界

- [`download`](../../crates/download/src/download/mod.rs) 管理 Tokio 运行时、候选分发、传输、校验和续传。
  测试方法和结果见[下载性能对照](download-performance.md)。
- `minecraft` 提供工作请求与结果。下载和安装通过 `Job` 与 `Progress` 读写状态。
  游戏启动使用 `launch::Request` 与 `launch::Event`。
- `i18n` 提供共享文案和语言偏好。持久化语言值为 `auto`、`zh-CN` 和 `en-US`。
  自动模式使用首个受支持的系统语言，回退语言为英语。
- Android 入口在启动前通过 `android::init()` 注册应用目录、APK 资源句柄与启动回调。

[核心库构建脚本](../build.rs)从[语言目录](../assets/locales/en-US.toml)生成静态译文，
再由 `bamboo-core` 在链接时注册。业务包仅依赖 `bamboo-i18n` 的语言状态和查询接口。
独立运行的内部库没有链接译文时使用源文案。
`tr!` 返回借用字符串。英语路径匹配译文，中文路径使用源文案。
`tr_format!` 支持带参数的文案并生成字符串。调用时显式传入命名参数，
例如 `tr_format!("全部 {total}", total = count)`。中文格式在调用处检查，
英文格式在核心库编译时检查。

## Lua 脚本

[Lua 原生模块](lua-modules.md)介绍桌面脚本入口、Core 模块接口、任务数据绑定及宿主集成。

## 安装与运行时

实例安装以版本清单为准，先验证客户端、依赖库和游戏资源，成功后保存实例。
重试可以复用已校验的文件。整合包所需文件全部就绪后才创建实例。
模组更新先校验新文件，再替换旧文件并更新登记，保留原有启停状态。

桌面端按版本资料选择 Java 主版本。运行时发现会检查 `JAVA_HOME`、`PATH`
和常见安装目录，并运行 Java 校验版本与架构。受管理的运行时完成归档校验
和运行检查后才进入安装目录。Android 运行时由平台宿主提供。
[Android 游戏宿主](../../android/docs/game-host.md)

## CurseForge 开发预览

在仓库根目录构建桌面版后运行本地样例。下例使用 POSIX shell，显式指定 `fast` 产物和临时目录。Windows 的可执行文件名为 `bamboo-launcher.exe`。
安装样例时，实际游戏文件仍可从 Mojang 和加载器渠道获取。

```sh
cargo build-platform desktop --profile fast --locked
mkdir -p target/curseforge-preview
TMPDIR="$PWD/target/curseforge-preview" python3 -B scripts/ui/curseforge_preview.py \
  --binary target/fast/bamboo-launcher
```

在应用的下载源中选择「CurseForge（预览）」。真实接口读取进程环境中的
`CURSEFORGE_API_KEY`。[预览脚本](../../scripts/ui/curseforge_preview.py)

## 主机回归

在仓库根目录执行以下命令。

```sh
bash scripts/core/test.sh --locked
```

用例位于 [test/core/](../../test/core/)。涉及模块私有实现的用例由对应源码
的 `#[cfg(test)]` 引入。命令以退出码 `0` 报告通过，工作区回归见
[构建与回归](../../docs/README.md#构建与回归)。
