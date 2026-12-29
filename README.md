<h1 align="center">
  <img src="ui/docs/previews/bamboo-launcher.svg" width="100%" alt="BambooLauncher">
</h1>

<p align="center"><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
<p align="center">适用于 Windows、Linux 和 Android 的 Minecraft Java 版启动器</p>

<p align="center">
  <a href="https://github.com/Eurya0x13/BambooLauncher/releases"><strong>下载桌面版</strong></a> ·
  <a href="https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml?query=branch%3Amain"><strong>获取 Android 验证版</strong></a> ·
  <a href="#第一次启动">快速开始</a> ·
  <a href="#语言与主题">语言与主题</a> ·
  <a href="#从源码构建">源码构建</a>
</p>

给朋友的生存服保留 Fabric 1.21.4，再建一个**实例**试试新整合包。每个实例都能单独设置游戏版本、加载器、Java 和模组。下次打开首页，选中最近玩过的实例，点击「启动游戏」即可继续。

[![BambooLauncher 首页，左侧显示当前实例和启动按钮，右侧可切换最近游玩的实例](ui/docs/previews/launcher-home.png)](ui/docs/previews/launcher-home.png)

## 下载与安装

| 平台 | 下载 | 安装 |
| --- | --- | --- |
| Windows · x86_64 | [桌面发布页](https://github.com/Eurya0x13/BambooLauncher/releases) | 下载以 `windows-x86_64.zip` 结尾的压缩包，解压后运行 `BambooLauncher.exe`。 |
| Linux · x86_64 | [桌面发布页](https://github.com/Eurya0x13/BambooLauncher/releases) | 下载以 `linux-x86_64.tar.gz` 结尾的压缩包，解压后运行 `./bamboo-launcher`。 |
| Android 10+ · ARM64 | [主分支构建](https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml?query=branch%3Amain) | 打开一次成功的构建，在 **Artifacts** 下载 `bamboo-android-arm64-validation`，解压后安装 APK。 |

桌面版可在「设置 → 关于」检查更新。发布页还没有适用的软件包时，可以[从源码构建](#从源码构建)。

## 第一次启动

1. **添加账户。** 点击左下角的账户入口，选择「添加账户」。支持微软登录、离线账户和外置登录。
2. **准备游戏。** 在首页点击「新建实例」，选择游戏版本和加载器。玩原版就选「原版」。已有游戏目录或整合包时，可从「实例」页导入。
3. **启动游戏。** 安装完成后，在首页选中实例，核对版本并点击「启动游戏」。桌面端缺少所需 Java 时，可在「设置 → Java 运行时」添加本地路径或下载 JRE。

<details>
<summary><strong>账户、皮肤与披风</strong></summary>

离线账户和微软账户共用本机导入的皮肤。离线账户共用本地披风库，每个微软账户只显示自己拥有的官方披风。每个账户独立保存穿戴状态。

- **微软账户**通过系统浏览器授权。在「皮肤与披风」里可上传或重置皮肤，也可穿戴或隐藏已有披风。
- **离线账户**可选内置的 Steve、Alex 或本地 PNG。在「皮肤与披风」的披风库导入 64×32 PNG（最大 1 MiB），试穿后点击「穿戴披风」。离线皮肤和披风仅本机可见，无需额外下载组件。
- **外置登录**使用可信皮肤站提供的 HTTPS Yggdrasil API 根地址和专用凭据。首次启动会下载 [authlib-injector](https://github.com/yushijinhun/authlib-injector)。**请勿向皮肤站提供微软密码。**

选择 PNG 后可以先查看角色正反面，再决定是否保存或上传。64×32 的旧版皮肤仅支持粗手臂。上面两个 Java 组件均按固定版本下载并校验 SHA-256。

[查看皮肤预览示例](ui/docs/previews/skin-pending.png)

</details>

## 语言与主题

本页展示的是启动器的默认深色主题，使用纯色背景和 100% 界面缩放。

| 偏好 | 设置位置 |
| --- | --- |
| 界面语言 | 在「设置 → 游戏管理 → 语言」选择简体中文、English (US) 或自动跟随系统。 |
| 游戏语言 | 在「设置 → 游戏管理」关闭「游戏语言跟随启动器」，即可单独设置 Minecraft 的语言。 |
| 外观 | 在「设置 → 外观」切换深色、浅色或跟随系统，也可以更换主题色和壁纸。 |

[查看默认外观设置](ui/docs/previews/launcher-theme.png)

## 管理实例

| 查看当前配置 | 查找游戏资源 |
| --- | --- |
| [![实例概览，查看加载器、Java、内存和游戏内容](ui/docs/previews/launcher-overview.png)](ui/docs/previews/launcher-overview.png) | [![资源页，按版本和加载器筛选并查看项目详情](ui/docs/previews/launcher-resources.png)](ui/docs/previews/launcher-resources.png) |
| 在「概览」核对运行环境，点击右侧条目管理模组、材质包和世界存档。 | 在「资源」选定分类和版本。安装模组前，先确认目标实例与加载器。 |

**准备更新整合包？** 先在「工具 → 实例恢复点」创建快照。只想备份一个世界时，打开「概览 → 世界存档 → 备份管理」。

**启动失败？** 先运行「工具 → 实例健康检查」。怀疑模组冲突时，用「安全启动」临时停用模组。在「日志」选择对应的启动时间，查看检查结果、游戏输出和退出原因。

**磁盘快满了？** 在「设置 → 游戏目录」查看[存储占用和目录明细](ui/docs/previews/settings-directories-after.png)。Linux 默认数据目录为 `~/.local/share/BambooLauncher`，共用文件在 `minecraft/`，实例配置与游戏目录在 `instances/`。

## 多人联机

已有服务器地址时，打开「多人联机 → 实例服务器」，选择目标实例后添加服务器。想和朋友一起玩本地存档时，可以用 [陶瓦联机](https://github.com/burningtnt/Terracotta)。

| 房主 | 访客 |
| --- | --- |
| 选择目标实例并点击「创建房间」。进入世界后选择「对局域网开放」，等节点连通后点击「复制邀请」。 | 选择匹配的实例，把邀请粘贴到「加入朋友的房间」，点击「加入房间」。使用旧版陶瓦时，可请房主改发房间码。 |

联机期间请保持启动器运行。建房会尝试陶瓦默认节点和 EasyTier 社区节点 `et.sumnight.top`。

<details>
<summary><strong>联机平台与 Android 模组兼容性</strong></summary>

陶瓦房间支持 Windows、macOS、Linux 的 x86_64 和 ARM64，以及 Android ARM64。Android 仅转发游戏端口，无需系统 VPN 权限。

Android 普通实例可加载模组 JAR 中的 Linux ARM64 glibc JNI 库。Fabric 1.21.4 搭配原版 Simple Voice Chat 已验证可进入世界。随包 Java 8、17、21、25 均通过原版 LZ4 JNI 回归。详见 [Android 游戏宿主](android/docs/game-host.md#glibc-模组兼容)。

</details>

## 从源码构建

桌面端需要 Rust 稳定版、Git 和 Python 3.11 或更高版本。Linux 用户请先安装下方依赖。

<details>
<summary><strong>Linux 构建依赖</strong></summary>

x86_64 Linux 使用仓库配置的 Clang 和 mold 链接。Ubuntu 24.04 可参考[构建工作流](.github/workflows/build-test.yml)安装开发包。

```sh
sudo apt install clang mold pkg-config libfontconfig1-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev
```

Void Linux 对应的基础包为 `clang`、`mold`、`libxkbcommon-devel` 和 `fontconfig-devel`。

</details>

在仓库根目录运行以下命令。日常开发使用继承 Release 的 `fast` 配置，保留调试信息。构建缓存和产物放在仓库的 `target/` 下。

平台构建会自动[准备补丁依赖](docs/README.md#上游依赖补丁)。首次检出、清空 `target/` 或更改补丁后，若要直接使用 Cargo 或 rust-analyzer，请先运行 `cargo build-platform prepare`。

```sh
cargo build-platform desktop --profile fast --locked
cargo run --profile fast -p bamboo-launcher
cargo test --profile fast --workspace --locked
```

桌面正式构建使用 `cargo build-platform desktop --release --locked`，产物和调试符号保留在 `target/release/`。

Android 的工具链、验证目录和签名配置见 [构建验证 APK](android/docs/README.md#构建验证-apk)。

<details>
<summary><strong>派生版本与桌面发布流程</strong></summary>

Bamboo 的 Microsoft Entra 应用 ID 会随程序分发，定义在 [应用配置](core/assets/microsoft-client-id.txt)。独立发布的派生版本可在构建时用 `BAMBOO_MICROSOFT_CLIENT_ID` 指定自己获批的应用 ID。该注册需要支持个人 Microsoft 账户和公共客户端流程，并通过 Minecraft Java Game Service API 审核。

发布时更新根目录 `Cargo.toml` 的 `workspace.package.version` 和 `Cargo.lock`，
再推送匹配的 `vX.Y.Z` 标签。[发布工作流](.github/workflows/release.yml)
会将 Linux 和 Windows x86_64 软件包上传到 GitHub Release 草稿。发布草稿后，桌面端即可检查更新。

</details>

## 开发文档

桌面与 Android 共用 Rust 核心库和 GPUI 界面。按任务选择入口。

| 开发方向 | 参考资料 |
| --- | --- |
| 构建和测试 | [仓库结构与回归](docs/README.md) · [测试矩阵](.github/workflows/test.yml) |
| 核心功能 | [实例、下载与 Java](core/docs/README.md) |
| 界面与交互 | [设计系统](ui/docs/DESIGN_SYSTEM.md) · [界面实拍](ui/docs/previews/README.md) · [设计参数](ui/assets/design/tokens.toml) |
| Android | [验证 APK](android/docs/README.md) · [游戏宿主](android/docs/game-host.md) · [帧同步](android/docs/frame-pacing.md) |
| Lua 扩展 | [原生模块](core/docs/lua-modules.md) · [窗口组件](ui/docs/lua-widgets.md) · [主题](ui/docs/lua-themes.md) |

## 项目与字体许可

BambooLauncher 采用 [GNU GPL v3](LICENSE)。

界面使用 [Google Sans](ui/assets/fonts/google-sans/OFL.txt)，JVM 参数使用 [Google Sans Code](ui/assets/fonts/google-sans-code/OFL.txt)。字体随应用分发，链接指向各自的许可文件。
