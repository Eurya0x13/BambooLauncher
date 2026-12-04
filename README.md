# BambooLauncher

Minecraft Java 版启动器。核心库负责实例、下载安装和运行时选择，桌面与 Android 共用 GPUI 界面。

## 桌面构建

安装 Python 3 与 JDK 17 或更高版本，然后从仓库根目录运行。

```sh
cargo build-platform desktop --release
cargo run --release
```

Linux 构建需要 Clang 和 mold（仓库为 x86-64 Linux 配置了这组链接工具），以及 libxkbcommon 和 Fontconfig 的开发包。Void Linux 对应的包为 `clang`、`mold`、`libxkbcommon-devel` 和 `fontconfig-devel`。

Bamboo 的 Microsoft Entra 应用 ID 会随程序分发，定义在 [应用配置](core/assets/microsoft-client-id.txt)。独立发布的派生版本可在构建时用 `BAMBOO_MICROSOFT_CLIENT_ID` 指定自己获批的应用 ID。该注册需要支持个人 Microsoft 账户和公共客户端流程，并通过 Minecraft Java Game Service API 审核。

## 使用

从「实例」创建原版或加载器实例，也可安装整合包。桌面端从「设置 → Java 运行时」配置本地 Java 或下载受管理的 JRE。游戏资源、模组和存档按目标实例管理。在「账户管理 → 添加账户」可选择微软登录或离线账户。微软登录使用系统浏览器，授权完成后会读取 Minecraft Java 版档案。

Linux 默认数据根为 `~/.local/share/BambooLauncher`。共用游戏文件位于 `minecraft/`，实例配置与游戏目录位于 `instances/`。

Android 普通游戏实例可以直接加载模组 JAR 内的 Linux ARM64 glibc JNI 库。已用 Fabric 1.21.4 和原版 Simple Voice Chat 验证进世界，随包 Java 8、17、21、25 均通过原版 LZ4 JNI 回归。 [Android 游戏宿主](android/docs/game-host.md#glibc-模组兼容)

「多人联机」可按实例保存、查询并连接 Minecraft Java 版服务器。Windows、macOS、Linux 的 x86_64 和 ARM64 版本，以及 Android ARM64，可在同一页创建或加入陶瓦房间。Android 的房间仅转发游戏端口，无需系统 VPN 权限。

房主在游戏内对局域网开放世界后，点击「复制邀请」发给朋友。访客将邀请粘贴到「加入朋友的房间」，即可通过房主已连通的公共节点发现房间。建房时会尝试陶瓦默认节点和 EasyTier 社区节点 `et.sumnight.top`。与旧版陶瓦联机时可以选择「复制房间码」。联机期间请保持 BambooLauncher 运行。 [陶瓦联机项目](https://github.com/burningtnt/Terracotta)

界面使用随应用分发的 Google Sans，JVM 参数使用 Google Sans Code。[Google Sans 许可](ui/assets/fonts/google-sans/OFL.txt) - [Google Sans Code 许可](ui/assets/fonts/google-sans-code/OFL.txt)

## 发布与更新

发布时同步更新 `core/Cargo.toml`、`ui/Cargo.toml` 和 `Cargo.lock` 中的版本，推送与版本匹配的 `vX.Y.Z` 标签。发布工作流构建 Linux 和 Windows x86_64 软件包并上传到 GitHub Release 草稿。发布草稿后，用户可从「设置 → 关于」检查新版并下载对应的软件包。

## 渲染优化与致谢

我们希望原版实例也能用上成熟的渲染优化。Bamboo 参考 Sodium（钠）的实现，在原版渲染路径中适配了动画图集的可见性判断、地形朝向剔除、实体角点复用，以及适用于不同渲染结构的粒子角点复用和批量顶点写入。实例加载 Sodium 或高清修复（OptiFine）时，Bamboo 会让出这些优化，由模组决定启用哪些功能。 [Sodium 源码](https://github.com/CaffeineMC/sodium)

Sodium 原始实现的版权归其相应权利人所有。Sodium 许可禁止转授许可，分发须符合上游许可的适用范围和声明要求。Bamboo 独立编写的适配代码适用本仓库的 GPLv3。 [Sodium 的 PolyForm Shield 1.0.0](https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/LICENSE.md) · [Bamboo 的 GPLv3](LICENSE)

感谢 Sodium 作者 JellySquid 和 CaffeineMC 的所有贡献者长期打磨这个优秀的优化模组，并把积累的经验分享给 Minecraft 社区。如果你喜欢 Sodium，或受益于这些优化，欢迎给作者买杯咖啡，支持 Sodium 持续开发。 [赞助 JellySquid](https://caffeinemc.net/donate)

## 开发文档

- [仓库结构、构建和回归](docs/README.md)
- [核心库、数据与开发预览](core/docs/README.md)
- [UI 设计系统](ui/docs/DESIGN_SYSTEM.md)
- [Android 验证 APK、游戏宿主和帧同步](android/docs/README.md)
