# Android 游戏宿主

启动器把运行时、游戏目录、classpath 和 JVM 参数交给 `GameActivity`。它在独立的 `:game` 进程中启动 Android OpenJDK，提供窗口、输入、原生库和音频，游戏退出后将结果交回启动器。 [启动参数](../../core/src/minecraft/launch/android.rs) · [GameActivity](../java/dev/bamboo/game/GameActivity.java) · [原生入口](../game/host/launch.c)

## 进程和资源

共用游戏文件和实例分别使用 `minecraft/` 和 `instances/`。应用私有目录保存账户、设置和解包的运行时。创建游戏目录时初始化分辨率、视距、模拟距离和画质，已有实例沿用自己的 `options.txt`。随包 JRE 使用 BambooJDK 8、17、21 和 25，按 Android ABI 选择归档并校验 SHA-256。解包路径含归档摘要，升级后会使用新目录。 [Android 目录](../../core/src/android.rs) · [BambooJDK 发布](https://github.com/Eurya0x13/BambooJDK/releases/tag/v0.1.0) · [运行时清单](../third_party/android-openjdk/runtimes.sha256)

## 原生库装载

| 接口 | 宿主如何提供 |
| --- | --- |
| LWJGL 2 | 随包的 Java 绑定和 ARM64 原生库通过 Bamboo 的 GLFW 与 Zig 兼容层调用 MobileGL。 [旧版 GL 接口](lwjgl2-compat.md) |
| LWJGL 3 | GLFW 客户端的 3.1.6、3.2.x 和 3.3.1–3.3.2 共用 3.3.3 绑定。3.4.1 与 3.4.3 各用对应核心库，共用 FreeType。启动器校验 Java JAR，宿主提供 JVM 所需的原生库名。 [原生库清单](../../scripts/android/prepare-lwjgl-natives.py) |
| JNA 与硬件信息 | 保留游戏的 JNA JAR，按声明的 ABI 提供 Android dispatch。3.4.0 从源码构建并复用 ARM64 libffi。5.1、6.1、7.0 使用上游原生库。OSHI 适配校验目标 JAR，CPU 和图形信息分别取自 Android 系统与 EGL 驱动。 [硬件适配](../java/dev/bamboo/game/AndroidHardware.java) |

## glibc 模组兼容

游戏宿主在模组加载前用 HotSpot 的 `JNIEnv` 启动 glibc-worker 借用线程运行时。GNU owner 负责打开和关闭库，JNI 调用和回调运行在原调用线程。SDK 串行执行多个调用线程的 GNU 调用，有两个普通调用线程槽位，另有一个槽位用于类加载器卸载。Android 原生库继续由 bionic 装载。ARM64 先完成 HotSpot 的网络、NIO 和 `SIGCHLD` 注册，再启用 SDK 的 x18 保护。 [JNI 桥](../game/glibc-worker/bridge.c) · [上游运行时契约](https://github.com/Eurya0x13/glibc-worker/blob/5698602be78f306dd38bc6abe6dfd58669dc4e7f/android-jni/docs/en/RUNTIME.md#borrowed-carriers-in-an-existing-art-process)

游戏入口正常返回后，由游戏线程释放自己的 SDK 上下文，生命周期线程尝试关闭 SDK。仍有活跃库或调用时，SDK 保留资源直到 `:game` 进程退出。 [原生入口](../game/host/launch.c) · [宿主生命周期](../java/dev/bamboo/game/GlibcWorker.java)

普通 APK 包含 GNU loader、glibc、GNU C++ 运行库和 Java 8、17、21、25 的 JNI 适配资料。按 SDK 清单打包各个库，GNU loader 通过清单中的 SONAME 解析 `libstdc++.so.6` 等依赖。模组调用 `System.load` 或 `System.loadLibrary` 时，SDK 按 ELF 的 SHA-256 匹配随 APK 安装的 LZ4 1.8.0、Snappy 1.1.10.12 和 Zstd JNI 1.5.7-4、1.5.7-6 原始库。新增 GNU JNI 制品需要通过借用线程 ABI 验证再加入清单。地平线随包的 SQLite JDBC 根据 BambooJDK 的 Android 运行时标识选择对应 ABI 的 Bionic 库。 [JVM 制品锁](../game/glibc-worker/jvm-profile.toml) · [GNU JNI 制品锁](../../scripts/android/glibc-worker/prepare-images.py)

## 游戏音频

**播放。** 默认使用 OpenAL Soft 的 Oboe 播放后端。AAudio 输出流无法打开时，Oboe 尝试 OpenSL ES。OpenAL Soft 的独立 OpenSL 后端也随包提供。游戏播放流请求低延迟、游戏用途和独占模式。Android 可以授予共享流，独占打开失败时以相同格式重试共享。默认采用设备采样率，应用指定其他采样率时允许 Oboe 以中等质量转换。 [OpenAL 构建](../../scripts/android/openal/build.sh) · [Android 低延迟音频指南](https://developer.android.com/games/sdk/oboe/low-latency-audio?hl=zh-cn)

AAudio 低延迟输出按当前设备的 burst 大小设置双缓冲。支持欠载计数时，控制线程使用 Oboe 的 `LatencyTuner` 在欠载后逐个 burst 增加缓冲，最多到该流容量。停止播放时停止检查，重建流时重新协商。显式设置的 OpenAL `period_size` 或 `periods` 优先。音频回调只负责混音。 [播放适配](../third_party/openal/oboe-playback.patch) · [Oboe 调节器](https://github.com/google/oboe/blob/1.11.2/src/common/LatencyTuner.cpp)

Oboe 的 OpenSL ES 后端从 Android `AudioManager` 取得内置输出的默认采样率和每个 burst 的帧数，缺失的属性分别沿用 Oboe 默认值。AAudio 使用打开后的流参数。外接耳机和蓝牙的实际缓冲可能更大。 [Oboe 接入指南](https://github.com/google/oboe/blob/main/docs/GettingStarted.md#obtaining-optimal-latency) · [流参数与生命周期](https://github.com/google/oboe/blob/main/docs/FullGuide.md)

**录音。** 模组首次打开随包 OpenAL 的录音设备时，由前台游戏 Activity 请求麦克风权限。授权后同一次调用继续打开设备，拒绝时向调用方返回设备不可用。同一会话的自动重试复用权限结果。普通音效播放无需麦克风权限。 [OpenAL 录音入口](../third_party/openal/capture-permission.patch) · [权限处理](../java/dev/bamboo/game/CapturePermission.java)

## Surface 生命周期

GLFW 和 SDL3 共用 Android 原生窗口。MobileGL 的 DirectGLES 通过 EGL 提交至 `ANativeWindow`。SDL3 的 Vulkan 路径通过 `vkCreateAndroidSurfaceKHR` 创建 Surface。启动页可显示系统 Vulkan 加载器枚举出的设备及游戏要求的扩展和功能，实际呈现能力在窗口上验证。SDL3 的随包 PanVK 选择与构建条件见 Android 构建说明。 [EGL 窗口](../game/host/window.c) · [SDL3 视频后端](../game/sdl3/video.c) · [Vulkan 能力要求](../../core/src/minecraft/launch/graphics.rs) · [随包 PanVK](README.md#随包-panvk)

Activity 暂停时撤销当前窗口的提交资格，失焦时释放按键和触控。渲染线程按 Surface 代际绑定 EGL，在帧边界解绑退役窗口。恢复后重新应用交换间隔，丢弃旧绑定的帧。当前绑定遇到 `EGL_BAD_SURFACE` 时尝试一次重绑，持续失败或上下文丢失会结束会话。

`BAMBOO_SURFACE_FIRST_SWAP` 标记该绑定首次成功交换。实际上屏时间取自游戏图层的呈现时间戳。 [帧同步与观测](frame-pacing.md) · [启动画面交接](startup-progress.md)

## 触控

游戏捕获鼠标时显示触控布局。默认左手用 WASD 移动，右手可以转动视角、跳跃、打开背包、按住挖掘或放置。按钮以外的触点进入游戏 Surface。失焦、系统取消、鼠标模式切换或 Surface 更换时释放按键和鼠标按钮。菜单中，350 ms 内的短按在松手时点击，长按或移动超过 4 dp 后拖动。Android 返回键映射为 Esc。 [默认布局](../controls/default.lua) · [触控路由](../game/host/touch.c)

Android 的触点、鼠标、输入法和悬浮按钮共用一条先进先出队列。GLFW 在游戏线程按入队顺序发送回调，只合并相邻的移动采样。同一按键可由多个来源同时按住，最后一个来源松开时才发送释放。进入或离开菜单会作废上一模式的触点和布局按键。 [事件分发](../game/host/input_dispatch.c)

要自定义，把 Lua 文件保存到应用外部文件目录 `Android/data/com.eurya0x13.bamboo.launcher/files/touch-layout.lua`，下次启动游戏时生效。移走文件可恢复默认布局。脚本返回按钮数组，可根据 `language`（`zh-CN` 或 `en-US`）选择文字。

```lua
return {
    { label = "跳", anchor = "bottom_right", x = 16, y = 72,
      width = 56, height = 48, on_press = "press Space", on_release = "release Space" },
    { label = "包", anchor = "bottom_right", x = 76, y = 72,
      width = 48, height = 48, on_release = "tap E" },
}
```

`anchor` 取 `top_left`、`top_right`、`bottom_left` 或 `bottom_right`。从安全区对应角向内量取 `x` 和 `y`，位置和尺寸均用 dp。`description` 可提供读屏说明。绑定支持大写 A–Z、0–9、`Space`、`MouseLeft` 和 `MouseRight`。长按使用成对的 `press` 和 `release`。一次点击可绑定在按下或松开时，取消触摸不会触发松开时的点击。

启动器为每次游戏启动创建独立的 mlua 状态，在运行脚本和校验布局后释放。JNI 只向宿主传递一份布局数据。游戏按钮的按键和鼠标事件沿现有队列送到游戏线程。自定义布局加载失败会记录原因并使用内置布局。

可编辑的原版输入框处理触摸后会调起系统键盘，Bamboo 用该触点决定需要上移多少。SDL3 游戏通过文本输入请求和区域报告位置。手动点「输入」也能调起键盘，在世界里会先通过默认聊天键 T 打开聊天栏。键盘只改变游戏画面的显示位置，触摸坐标按同样的距离还原。游戏保管正文、光标和选区，输入法只在确认候选后提交字符。返回键收起键盘，回车交给当前游戏控件处理。 [Android 文本输入指南](https://developer.android.com/games/agdk/add-support-for-text-input)

## Minecraft Java Agent

Core 按客户端映射、实际渲染结构和已加载的模组选择优化路径。发现钠或高清修复时由模组管理动画图集。Bamboo 接管时保留动画时钟、重新可见时的补传和资源重载语义。各版本覆盖范围及开关由 Core 文档维护。Android 的 LWJGL 3 适配还会限制 F3 的 GPU 计时查询频率，手动性能记录仍使用游戏原有频率。 [共享渲染优化](../../core/docs/rendering-optimizations.md) · [Android Agent](../java/dev/bamboo/terrain/LauncherAgent.java) · [F3 回归](../../test/android/java/GpuHudTest.java)

## 独立验证入口

窗口与 JVM、音频回环和 glibc JNI 的构建命令、数据口径及通过条件见[游戏宿主验证](game-host-tests.md)。
