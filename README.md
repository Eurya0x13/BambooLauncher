<h1 align="center">
  <img src="ui/docs/previews/bamboo-launcher.svg" width="100%" alt="BambooLauncher">
</h1>

<p align="center"><strong>面向桌面与 Android 的 Minecraft Java 版启动器</strong></p>

<p align="center">
  <a href="#下载与安装">下载</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#多人联机">联机</a> ·
  <a href="ui/docs/previews/README.md">界面预览</a> ·
  <a href="#桌面构建">构建</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/instance-overview-dark-en.png">
  <img src="ui/docs/previews/instance-overview-light.png" width="100%" alt="实例概览，左侧查看运行配置和启动设置，右侧进入模组、材质包、光影、数据包和世界存档">
</picture>

在 BambooLauncher 里，一套游戏环境就是一个**实例**。你可以为朋友的生存服保留 Fabric 1.21.4，同时用另一个实例试玩新整合包。两个实例的 Java、模组和存档都能分开管理。

## 下载与安装

| 平台 | 获取方式 |
| --- | --- |
| **Windows**<br>x86_64 | 在 [Releases](https://github.com/Eurya0x13/BambooLauncher/releases) 下载以 `windows-x86_64.zip` 结尾的压缩包，解压后运行 `BambooLauncher.exe`。 |
| **Linux**<br>x86_64 | 在 [Releases](https://github.com/Eurya0x13/BambooLauncher/releases) 下载以 `linux-x86_64.tar.gz` 结尾的压缩包，解压后运行 `./bamboo-launcher`。 |
| **Android**<br>ARM64 | 打开 [Build and test](https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml) 中成功的主分支构建，在 Artifacts 下载 `bamboo-android-arm64-validation`。解压后安装验证 APK，最低支持 Android 10（API 29）。 |

桌面版可在「设置 → 关于 → 检查更新」获取新版。如果发布页还没有适合你的安装包，可以[从源码构建](#桌面构建)。

## 快速开始

1. **添加账户**　打开「账户管理 → 添加账户」，选择微软登录、离线账户或外置登录。
2. **准备实例**　在「实例 → 新建实例」选择游戏版本和加载器。也可以导入已有实例，或直接下载整合包。
3. **启动游戏**　安装完成后打开实例，确认版本并点击「启动游戏」。桌面端可在「设置 → Java 运行时」选择本地 Java 或下载受管理的 JRE。

<details>
<summary><strong>账户、皮肤与披风</strong></summary>

- **微软登录**　通过系统浏览器授权。在「皮肤与披风」中上传或重置皮肤，穿戴或隐藏已拥有的披风。
- **离线账户**　可选 Steve、Alex 或本地 PNG 皮肤。头像从皮肤生成，皮肤仅本机可见。首次保存会下载 [OfflineSkinInjector](https://github.com/NaivG/OfflineSkinInjector)。
- **外置登录**　填写可信皮肤站的 HTTPS Yggdrasil API 根地址和专用凭据。首次启动会下载 [authlib-injector](https://github.com/yushijinhun/authlib-injector)。**请勿向皮肤站提供微软密码。**

两个 Java 组件均按固定版本下载并校验 SHA-256。

</details>

## 管理实例

| 整理实例 | 检查与维护 |
| :--- | :--- |
| [![按名称、分组、版本和加载器筛选实例](ui/docs/previews/instances-light.png)](ui/docs/previews/instances-light.png) | [![实例工具列表与健康检查范围](ui/docs/previews/instance-tools.png)](ui/docs/previews/instance-tools.png) |
| 把常玩的实例置顶，按服务器或玩法分组。忘了名字时，可以按版本和加载器筛选。 | 启动失败时先做健康检查。怀疑模组冲突时，用安全启动临时停用模组，保留原有配置。 |

- **安装内容**　在「资源」选择目标实例，搜索兼容的模组、材质包、光影或数据包。已有文件可以从实例内导入。
- **备份存档**　打开「概览 → 世界存档 → 备份管理」。准备更换加载器或调整模组时，也可以在「工具」创建实例恢复点。
- **排查问题**　在「日志」按启动时间查看检查结果、退出原因和游戏日志。

Linux 默认数据目录为 `~/.local/share/BambooLauncher`。共用游戏文件位于 `minecraft/`，实例配置与游戏目录位于 `instances/`。

## 多人联机

在「多人联机」中按实例保存、查询并连接服务器，也可以用 [陶瓦联机](https://github.com/burningtnt/Terracotta) 邀请朋友进入自己的世界。

1. **房主**　在「多人联机」创建房间，在游戏内对局域网开放世界，等节点连通后点击「复制邀请」。
2. **访客**　把邀请粘贴到「加入朋友的房间」，点击「加入房间」。与旧版陶瓦联机时，房主可以改用「复制房间码」。

联机期间请保持 BambooLauncher 运行。建房时会尝试陶瓦默认节点和 EasyTier 社区节点 `et.sumnight.top`。

<details>
<summary><strong>联机平台与 Android 兼容性</strong></summary>

陶瓦房间支持 Windows、macOS、Linux 的 x86_64 和 ARM64 版本，以及 Android ARM64。Android 房间仅转发游戏端口，无需系统 VPN 权限。

Android 普通游戏实例可直接加载模组 JAR 内的 Linux ARM64 glibc JNI 库。Fabric 1.21.4 与原版 Simple Voice Chat 已验证可进入世界，随包 Java 8、17、21、25 均通过原版 LZ4 JNI 回归。详见 [Android 游戏宿主](android/docs/game-host.md#glibc-模组兼容)。

</details>

## 桌面构建

准备 Rust 稳定版、Python 3 和 JDK 17 或更高版本。Linux 还需要下列系统依赖。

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

在仓库根目录运行以下命令。首次构建会下载 Java Agent 的依赖。

```sh
cargo build-platform desktop --release --locked
```

构建成功后，从 `target/release/` 运行 `bamboo-launcher`（Windows 下为 `bamboo-launcher.exe`），也可以在仓库根目录执行 `cargo run --release -p bamboo-launcher`。

Android 的工具链、验证目录和签名配置见 [构建验证 APK](android/docs/README.md#构建验证-apk)。

<details>
<summary><strong>派生版本与桌面发布流程</strong></summary>

Bamboo 的 Microsoft Entra 应用 ID 会随程序分发，定义在 [应用配置](core/assets/microsoft-client-id.txt)。独立发布的派生版本可在构建时用 `BAMBOO_MICROSOFT_CLIENT_ID` 指定自己获批的应用 ID。该注册需要支持个人 Microsoft 账户和公共客户端流程，并通过 Minecraft Java Game Service API 审核。

发布时同步更新 `core/Cargo.toml`、`ui/Cargo.toml` 和 `Cargo.lock` 中的版本，再推送匹配的 `vX.Y.Z` 标签。[发布工作流](.github/workflows/release.yml)会将 Linux 和 Windows x86_64 软件包上传到 GitHub Release 草稿。发布草稿后，桌面端即可检查更新。

</details>

## 开发文档

桌面与 Android 共用 Rust 核心库和 GPUI 界面。按任务选择入口。

| 开发方向 | 参考资料 |
| --- | --- |
| 构建和测试 | [仓库结构与回归](docs/README.md) · [测试矩阵](.github/workflows/test.yml) |
| 核心功能 | [实例、下载与 Java](core/docs/README.md) · [渲染优化](core/docs/rendering-optimizations.md) |
| 界面与交互 | [设计系统](ui/docs/DESIGN_SYSTEM.md) · [界面实拍](ui/docs/previews/README.md) · [设计参数](ui/assets/design/tokens.toml) |
| Android | [验证 APK](android/docs/README.md) · [游戏宿主](android/docs/game-host.md) · [帧同步](android/docs/frame-pacing.md) |
| Lua 扩展 | [原生模块](core/docs/lua-modules.md) · [窗口组件](ui/docs/lua-widgets.md) · [主题](ui/docs/lua-themes.md) |

## 渲染优化与致谢

我们希望原版实例也能用上成熟的渲染优化。Bamboo 参考 Sodium（钠）的实现，在原版渲染路径中适配了动画图集的可见性判断、地形朝向剔除、实体角点复用，以及适用于不同渲染结构的粒子角点复用和批量顶点写入。实例加载 Sodium 或高清修复（OptiFine）时，Bamboo 会让出这些优化，由模组决定启用哪些功能。 [Sodium 源码](https://github.com/CaffeineMC/sodium)

Sodium 原始实现的版权归其相应权利人所有。Sodium 许可禁止转授许可，分发须符合上游许可的适用范围和声明要求。Bamboo 独立编写的适配代码适用本仓库的 GPLv3。 [Sodium 的 PolyForm Shield 1.0.0](https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/LICENSE.md) · [Bamboo 的 GPLv3](LICENSE)

感谢 Sodium 作者 JellySquid 和 CaffeineMC 的所有贡献者长期打磨这个优秀的优化模组，并把积累的经验分享给 Minecraft 社区。如果你喜欢 Sodium，或受益于这些优化，欢迎给作者买杯咖啡，支持 Sodium 持续开发。 [赞助 JellySquid](https://caffeinemc.net/donate)

界面使用 [Google Sans](ui/assets/fonts/google-sans/OFL.txt)，JVM 参数使用 [Google Sans Code](ui/assets/fonts/google-sans-code/OFL.txt)。字体随应用分发，链接指向各自的许可文件。
