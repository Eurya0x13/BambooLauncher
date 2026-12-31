<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/readme-dark.webp">
    <img src="ui/docs/previews/readme-light.webp" width="100%" alt="BambooLauncher">
  </picture>
</h1>

<p align="center">
  <strong>一个实例，一座岛。</strong><br>
  适用于 Windows、Linux 和 Android 的开源 Minecraft Java 版启动器
</p>

<p align="center">
  <a href="#下载与安装"><strong>安装</strong></a> ·
  <a href="#第一次启动">上手</a> ·
  <a href="#排查与反馈">帮助</a> ·
  <a href="README.en.md">English</a>
</p>

给原版生存选云杉，给朋友的模组服选樱花。每座岛代表一个**实例**，保存游戏版本、加载器和启动设置。

## 下载与安装

**Windows 和 Linux · x86_64**<br>
[从源码运行桌面版](#从源码构建)。预编译包发布后可在 [GitHub Releases][releases] 下载。

<details>
<summary>桌面发布包的文件名和安装方法</summary>

- **Windows**：下载以 `windows-x86_64.zip` 结尾的压缩包，解压后打开 `BambooLauncher.exe`。
- **Linux**：下载以 `linux-x86_64.tar.gz` 结尾的压缩包，解压后运行 `./bamboo-launcher`。

在「设置 → 关于」检查更新。

</details>

**Android 10+ · ARM64 · 验证版**<br>
登录 GitHub，在[主分支构建列表][builds]中打开一次成功的构建。从 **Artifacts** 下载 `bamboo-android-arm64-validation`，解压后安装 APK。[手机上的存档与触控](#android)

> [!IMPORTANT]
> GitHub Actions 每次构建验证包都会生成新的签名密钥，正式包另行签名。签名不同的 APK 无法覆盖安装。
>
> **卸载会清除应用专属数据。** 换包前请导出实例，把存档、触控布局和设置另存到应用目录外。导出 `.mrpack` 时，「包含存档」和「包含本地内容」默认关闭。

## 第一次启动

1. **添加账户。** 打开「账户 → 添加账户」，选择微软登录、离线账户或外置登录。
2. **创建实例。** 在首页点「新建实例」。选好游戏版本后点「选择加载器」，选一个加载器或「不装，玩原版」。点「看看成品」，起名、挑选地景，再点「创建实例」。
3. **开始游玩。** 安装完成后，在首页选中实例，点击「启动游戏」。下次可以在「最近游玩」找到这座岛。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/readme/desktop-home-dark-zh.webp">
  <img src="ui/docs/previews/readme/desktop-home-light-zh.webp" width="100%" alt="桌面首页，当前选中松风山居，下方是最近游玩的五座岛">
</picture>

<p align="center">
  <a href="ui/docs/previews/readme/desktop-home-light-zh.webp">浅色首页</a> ·
  <a href="ui/docs/previews/readme/desktop-home-dark-zh.webp">深色首页</a> ·
  <a href="ui/docs/previews/readme/desktop-detail-dark-zh.webp">实例详情</a><br>
  <sub>Linux 桌面开发版 · 实例与游玩记录均为示例</sub>
</p>

**已有游戏目录或整合包？** 打开「实例 → 导入」，选择「导入实例」或「导入整合包」。窄屏上点「新建实例」旁的下拉箭头。

**想让两个原版实例的存档分开？** 通过「新建实例」创建的原版实例默认共用游戏目录。创建前，在「设置 → 常规 → 全局版本隔离」选择「隔离所有实例」。已有实例沿用原来的目录。

## 模组与整合包

在「资源 → 模组」选择已装有兼容加载器的**目标实例**。游戏版本和加载器筛选默认跟随实例。在 Modrinth 搜索模组，点击「安装」，核对版本后「确认安装」。安装整合包则会创建新实例。

**更新前，备份世界。** 先退出游戏，在实例详情的「世界存档」里点击世界旁的「备份」。窄屏上可在「更多操作」中找到它。在「备份管理」里可以「恢复为副本」或「导出 ZIP」。

**更新后遇到问题？** 更新模组、整合包或更换加载器时，启动器会自动记录恢复点。打开「工具 → 实例恢复点」，核对变更后选择「回滚」。回滚保留世界存档和更新后自行添加的文件。若相关文件已被修改，回滚会停止。

## Android

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/docs/previews/readme/pixel7-instances-dark-zh.webp">
  <img src="ui/docs/previews/readme/pixel7-instances-light-zh.webp" width="100%" alt="Pixel 7 模拟器的横屏实例页，四座岛代表四个示例实例，下方是启动栏">
</picture>

<p align="center">
  <a href="ui/docs/previews/readme/pixel7-instances-light-zh.webp">浅色实例页</a> ·
  <a href="ui/docs/previews/readme/pixel7-instances-dark-zh.webp">深色实例页</a> ·
  <a href="ui/docs/previews/readme/pixel7-home-light-zh.webp">手机首页</a><br>
  <sub>Pixel 7 模拟器 · 2400 × 1080 · 420 dpi · 示例数据</sub>
</p>

### 把电脑上的世界带到手机

两台设备连入同一局域网，退出游戏。两端各选一个已有实例，确保 Minecraft 版本、加载器及其版本一致。在实例详情中打开「工具 → 局域网传输」。

1. **电脑端**选择「发送」，勾选「包含存档」。这会分享该游戏目录下的**所有可用世界**。只传存档时，取消勾选「模组、资源包和光影」。点击「生成配对码」，保持分享页面打开。
2. **手机端**选择「接收」，输入配对码，点击「核对文件」。模组能执行代码，请确认配对码来自可信设备，核对文件列表后再点「确认接收」。

### 触控与游戏画面

- **边跑边转向。** 从「经典二指」「四指爪」或「滑切十字键」开始调整[触控布局](android/docs/game-host.md#触控)。把摇杆推到「跑」标记再松手可锁定疾跑，按住动作键也能拖动转向。聊天可用系统输入法。
- **查看进度和负载。** [启动画面](android/docs/startup-progress.md)按阶段显示进度。进入游戏后，可在性能浮窗查看帧率、CPU 和内存占用。

<details>
<summary>随包 Java、原生模组与真机记录</summary>

APK 随附 BambooJDK 8、17、21 和 25 的 ARM64 运行时。启动器会扫描模组 JAR 中的 Linux ARM64 JNI 库；自定义临时目录会关闭这项扫描。详见[游戏宿主与 glibc 兼容性](android/docs/game-host.md#glibc-模组兼容)。

本页 Android 截图取自运行验证版 APK 的 Pixel 7 模拟器，使用示例数据。[旧版游戏的真机记录](android/docs/lwjgl2-compat.md)确认了 Minecraft 1.8.9 和 1.12.2 保存后正常退出。

</details>

## 游玩指南

<details>
<summary><strong>连接服务器，或邀请朋友加入本地世界</strong></summary>

有服务器地址时，在「多人联机」选好实例，点击「添加服务器」。输入地址并「保存」，再点服务器旁的「进入」。

想一起玩本地存档时，可以用[陶瓦联机](https://github.com/burningtnt/Terracotta)：

- **房主**选择实例并点击「创建房间」。进入世界后选择「对局域网开放」，等节点连通后点击「复制邀请」。
- **访客**选择匹配的实例，在「加入朋友的房间」粘贴邀请，点击「加入」。房间就绪后，点击「启动并连接」。使用旧版陶瓦时，可请房主选择「仅复制房间码」。

联机期间请保持启动器运行。建房会尝试陶瓦默认节点和 EasyTier 社区节点 `et.sumnight.top`。Android 只转发游戏端口，无需系统 VPN 权限。

</details>

<details>
<summary><strong>登录、更换皮肤与披风</strong></summary>

微软账户和离线账户共享本机导入的皮肤，分别保存穿戴状态。选择 PNG 后可以先预览角色正反面。

- **微软登录**通过系统浏览器授权。在「皮肤与披风」里可上传或重置皮肤，穿戴或隐藏账户已有的官方披风。
- **离线账户**可用内置的 Steve、Alex 或本地皮肤。导入披风时选择 64×32 PNG（最大 1 MiB），试穿后点「保存外观」。离线外观仅本机可见。
- **外置登录**使用可信皮肤站的 HTTPS Yggdrasil API 根地址和单独的凭据。首次启动会下载并校验 [authlib-injector](https://github.com/yushijinhun/authlib-injector)。**请勿向皮肤站提供微软密码。**

</details>

<details>
<summary><strong>调整语言、主题和壁纸</strong></summary>

在「设置 → 常规 → 启动器语言」选择简体中文、English (US) 或跟随系统。关闭「游戏语言跟随启动器」后，可以在 Minecraft 里单独设置语言。

「设置 → 外观」可切换深色、浅色或跟随系统，也可更换主题色和壁纸。

</details>

## 排查与反馈

**游戏启动失败？** 打开对应的实例详情：

1. 在「工具 → 实例健康检查」查看 Java、游戏文件和模组依赖的检查结果。桌面端可在「设置 → Java」添加本地路径或下载 JRE。
2. 怀疑模组冲突时，打开「工具 → 安全启动」，只勾选「模组」，再点「安全启动」。这次启动使用独立目录，暂时停用模组，不载入原存档。
3. 在「日志」按启动时间找到失败记录，查看启动检查、游戏输出和退出原因。

**磁盘快满了？** 在「设置 → 存储」查看各目录的空间占用。Linux 默认数据目录是 `~/.local/share/BambooLauncher`，其中 `minecraft/` 存放共享文件，`instances/` 存放实例配置和隔离的游戏文件。

[提交问题][issues]时请附上平台、启动器版本、游戏版本、加载器和复现步骤。Android 可参考[诊断采集指南](android/docs/collect-debug.md)。分享日志前请移除个人信息和凭据。

## 从源码构建

桌面端需要稳定版 Rust、Git 和 Python 3.11+。Linux 用户请先安装系统依赖。

<details>
<summary>Linux 构建依赖</summary>

仓库在 x86_64 Linux 上使用 Clang 和 mold。Ubuntu 24.04 可按[构建工作流](.github/workflows/build-test.yml)安装：

```sh
sudo apt install clang mold pkg-config libfontconfig1-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev
```

Void Linux 的基础包为 `clang`、`mold`、`libxkbcommon-devel` 和 `fontconfig-devel`。

</details>

在仓库根目录构建并运行桌面版。`fast` 继承 Release 配置并保留调试信息，产物在 `target/fast/`。

```sh
cargo build-platform desktop --profile fast --locked
cargo run --profile fast --locked -p bamboo-launcher
```

构建 Android 版请按[验证 APK 指南](android/docs/README.md#构建验证-apk)准备工具链、验证目录和签名。

<details>
<summary>准备依赖、运行测试和构建桌面发布版</summary>

平台构建会自动[准备补丁依赖](docs/README.md#上游依赖补丁)。首次检出、清空 `target/` 或修改补丁后，若要直接调用 Cargo 或启动 rust-analyzer，请先在仓库根目录运行 `cargo build-platform prepare`。

```sh
cargo test --profile fast --workspace --locked
cargo build-platform desktop --release --locked
```

可执行文件和调试符号保留在 `target/release/`。[发布工作流](.github/workflows/release.yml)会核对 `vX.Y.Z` 标签与工作区版本，并将两个平台的压缩包附到 GitHub Release 草稿。

独立分发的派生版本可在构建时用 `BAMBOO_MICROSOFT_CLIENT_ID` 指定自己获批的 Microsoft Entra 应用 ID。注册需支持个人 Microsoft 账户、公共客户端流程，并通过 Minecraft Java Game Service API 审核。

</details>

## 开发文档

桌面与 Android 共用 Rust 核心和 GPUI 界面。

- **构建与测试** · [仓库指南](docs/README.md) · [测试矩阵](.github/workflows/test.yml) · [实例、下载与 Java](core/docs/README.md)
- **界面** · [设计系统](ui/docs/DESIGN_SYSTEM.md) · [设计令牌](ui/assets/design/tokens.toml) · [地景资源](crates/ui-home/assets/README.md) · [桌面实拍](#第一次启动) · [手机实拍](#android)
- **Android** · [游戏宿主](android/docs/game-host.md) · [帧同步](android/docs/frame-pacing.md) · [触摸验证](android/docs/touch-validation.md)
- **Lua** · [原生模块](core/docs/lua-modules.md) · [窗口组件](ui/docs/lua-widgets.md) · [主题](ui/docs/lua-themes.md)

## 项目与字体许可

BambooLauncher 采用 [GNU GPL v3](LICENSE)。随应用分发的字体：[Google Sans](ui/assets/fonts/google-sans/OFL.txt)、[Google Sans Code](ui/assets/fonts/google-sans-code/OFL.txt) 和 [Bamboo Title Serif（Noto Serif SC 子集）](ui/assets/fonts/noto-serif-sc/OFL.txt)。

[releases]: https://github.com/Eurya0x13/BambooLauncher/releases
[builds]: https://github.com/Eurya0x13/BambooLauncher/actions/workflows/build-test.yml?query=branch%3Amain
[issues]: https://github.com/Eurya0x13/BambooLauncher/issues
