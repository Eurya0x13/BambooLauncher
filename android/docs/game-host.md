# Android 游戏宿主

启动器把运行时、游戏目录、classpath 和 JVM 参数交给 `GameActivity`。它在独立的 `:game` 进程中启动 Android OpenJDK，提供窗口、输入、原生库和音频，游戏退出后将结果交回启动器。 [启动参数](../../core/src/minecraft/launch/android.rs) · [GameActivity](../java/dev/bamboo/game/GameActivity.java) · [原生入口](../game/host/launch.c)

## 进程和资源

共用游戏文件和实例分别使用 `minecraft/` 和 `instances/`。应用私有目录保存账户、设置和解包的运行时。创建游戏目录时初始化分辨率、视距、模拟距离和画质，已有实例沿用自己的 `options.txt`。随包 JRE 使用 BambooJDK 8、17、21 和 25，按 Android ABI 选择归档并校验 SHA-256。解包路径含归档摘要，升级后会使用新目录。 [Android 目录](../../core/src/android.rs) · [BambooJDK 发布](https://github.com/Eurya0x13/BambooJDK/releases/tag/v0.1.2) · [运行时清单](../third_party/android-openjdk/runtimes.sha256)

## 原生库装载

| 接口 | 宿主如何提供 |
| --- | --- |
| LWJGL 2 | 随包的 Java 绑定和 ARM64 原生库通过 Bamboo 的 GLFW 与 Zig 兼容层调用所选的 OpenGL 渲染器。 [旧版 GL 接口](lwjgl2-compat.md) |
| LWJGL 3 | GLFW 客户端的 3.1.6、3.2.x 和 3.3.1–3.3.2 共用 3.3.3 绑定。3.4.1 与 3.4.3 各用对应核心库，共用 FreeType。26.4 的 `3.4.3-mojang` 保留原版 Java 绑定，与 26.3 共用 3.4.3 的 SDL3 原生库。构建时按 LWJGL 绑定核验 Shaderc 中的 SPIRV-Tools 导出，确保游戏能校验着色器。 [原生库清单](../../scripts/android/prepare-lwjgl-natives.py) |
| JNA 与硬件信息 | 保留游戏的 JNA JAR，按声明的 ABI 提供 Android dispatch。3.4.0 从源码构建并复用 ARM64 libffi。5.1、6.1、7.0 使用上游原生库。OSHI 适配校验目标 JAR，CPU 和图形信息分别取自 Android 系统与 EGL 驱动。 [硬件适配](../java/dev/bamboo/game/AndroidHardware.java) |

## glibc 模组兼容

游戏宿主在模组加载前用 HotSpot 的 `JNIEnv` 启动 glibc-worker 借用线程运行时。GNU owner 负责打开和关闭库。普通 JNI 调用可以在各自的调用线程上并发执行，每个线程拥有独立的 GNU 栈和逻辑 TLS。库的加载和卸载需要独占访问。Android 原生库继续由 bionic 装载。ARM64 先完成 HotSpot 的网络、NIO 和 `SIGCHLD` 注册，再启用 SDK 的 x18 保护。 [JNI 桥](../game/glibc-worker/bridge.c) · [上游运行时契约](https://github.com/Eurya0x13/glibc-worker/blob/baa0a893c214cd2ff70b93ecb3ead51115260383/android-jni/docs/en/RUNTIME.md#borrowed-carriers-in-an-existing-art-process)

游戏入口正常返回后，由游戏线程释放自己的 SDK 上下文，生命周期线程尝试关闭 SDK。仍有活跃库或调用时，SDK 保留资源直到 `:game` 进程退出。 [原生入口](../game/host/launch.c) · [宿主生命周期](../java/dev/bamboo/game/GlibcWorker.java)

普通 APK 包含 GNU loader、glibc、GNU C++ 运行库和 Java 8、17、21、25 的 JNI 适配资料。按 SDK 清单打包各个库，GNU loader 通过清单中的 SONAME 解析 `libstdc++.so.6` 等依赖。模组调用 `System.load` 或 `System.loadLibrary` 时，SDK 按 ELF 的 SHA-256 匹配随 APK 安装的 LZ4 1.8.0、Snappy 1.1.10.12 和 Zstd JNI 1.5.7-4、1.5.7-6 原始库。新增 GNU JNI 制品需要通过借用线程 ABI 验证再加入清单。地平线随包的 SQLite JDBC 根据 BambooJDK 的 Android 运行时标识选择对应 ABI 的 Bionic 库。 [JVM 制品锁](../game/glibc-worker/jvm-profile.toml) · [GNU JNI 制品锁](../../scripts/android/glibc-worker/prepare-images.py)

## 游戏音频

**播放。** 默认使用 OpenAL Soft 的 Oboe 播放后端。AAudio 输出流无法打开时，Oboe 尝试 OpenSL ES。OpenAL Soft 的独立 OpenSL 后端也随包提供。游戏播放流请求低延迟、游戏用途和独占模式。Android 可以授予共享流，独占打开失败时以相同格式重试共享。默认采用设备采样率，应用指定其他采样率时允许 Oboe 以中等质量转换。 [OpenAL 构建](../../scripts/android/openal/build.sh) · [Android 低延迟音频指南](https://developer.android.com/games/sdk/oboe/low-latency-audio?hl=zh-cn)

AAudio 低延迟输出按当前设备的 burst 大小设置双缓冲。支持欠载计数时，控制线程使用 Oboe 的 `LatencyTuner` 在欠载后逐个 burst 增加缓冲，最多到该流容量。停止播放时停止检查，重建流时重新协商。显式设置的 OpenAL `period_size` 或 `periods` 优先。音频回调只负责混音。 [播放适配](../third_party/openal/oboe-playback.patch) · [Oboe 调节器](https://github.com/google/oboe/blob/1.11.2/src/common/LatencyTuner.cpp)

Oboe 的 OpenSL ES 后端从 Android `AudioManager` 取得内置输出的默认采样率和每个 burst 的帧数，缺失的属性分别沿用 Oboe 默认值。AAudio 使用打开后的流参数。外接耳机和蓝牙的实际缓冲可能更大。 [Oboe 接入指南](https://github.com/google/oboe/blob/main/docs/GettingStarted.md#obtaining-optimal-latency) · [流参数与生命周期](https://github.com/google/oboe/blob/main/docs/FullGuide.md)

**录音。** 模组首次打开随包 OpenAL 的录音设备时，由前台游戏 Activity 请求麦克风权限。授权后同一次调用继续打开设备，拒绝时向调用方返回设备不可用。同一会话的自动重试复用权限结果。普通音效播放无需麦克风权限。 [OpenAL 录音入口](../third_party/openal/capture-permission.patch) · [权限处理](../java/dev/bamboo/game/CapturePermission.java)

## Surface 生命周期

GLFW 和 SDL3 共用 Android 原生窗口。MobileGL 的 DirectGLES 通过 EGL 提交至 `ANativeWindow`。Zink 通过独立的 [Mesa EGL 平台](../third_party/zink/platform_bamboo.c) 将窗口交给 Kopper，后者管理 Vulkan 交换链。SDL3 的原生 Vulkan 路径通过 `vkCreateAndroidSurfaceKHR` 创建 Surface。驱动可自动选择或手动指定。自动模式在系统能力不足时，根据设备选择 Adreno 的 Turnip 或 Mali 的 PanVK。LWJGL 和 SDL3 共用选定的加载器，窗口和交换链仍由 Android 管理。 [EGL 窗口](../game/host/window.c) · [SDL3 视频后端](../game/sdl3/video.c) · [Vulkan 能力要求](../../core/src/minecraft/launch/graphics.rs) · [随包 Vulkan 驱动](README.md#随包-vulkan-驱动)

Zink 保留 OpenGL 的窗口坐标，由 Android 合成器旋转画面。此时 [Android WSI](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp#2572) 可能每帧返回 `VK_SUBOPTIMAL_KHR`。Kopper 对照[交换链创建时的方向和尺寸](../third_party/zink/bamboo_wsi.h)，仅在旋转条件未变、尺寸一致且仍支持恒等变换时复用。取图过期和窗口替换仍按原路径处理。

Activity 暂停时撤销当前窗口的提交资格，失焦时释放按键和触控。渲染线程按 Surface 代际绑定 EGL，在帧边界解绑退役窗口。恢复后重新应用交换间隔，丢弃旧绑定的帧。当前绑定遇到 `EGL_BAD_SURFACE` 时尝试一次重绑，持续失败或上下文丢失会结束会话。

`BAMBOO_SURFACE_FIRST_SWAP` 标记该绑定首次成功交换。实际上屏时间取自游戏图层的呈现时间戳。 [帧同步与观测](frame-pacing.md) · [启动画面交接](startup-progress.md)

## 游戏模式与性能提示

[GamePerformanceManager](../java/dev/bamboo/game/GamePerformanceManager.java) 只跟踪真实游戏会话。Android 12 起在恢复前台时读取系统游戏模式，保留系统的 [Game Mode 干预](https://developer.android.com/games/optimize/adpf/gamemode/gamemode-api)。Android 13 起通过 [GameState](https://developer.android.com/reference/android/app/GameState) 分别报告游戏场景和加载状态。初次加载持续到启动交接，暂停或退出时清除提示，返回前台后读取最新状态。

现代客户端沿用 [启动映射](../java/dev/bamboo/terrain/StartupPatch.java)，根据唯一的 ClientLevel 字段赋值判断世界是否挂载。世界内按可中断游戏上报，卸载后回到菜单。客户端或 Gui 的加载遮罩单独标记资源重载。宿主复用前台控件刷新读取最新快照，短于采样周期的变化可能合并。缺少可信结构时保留未知状态，不根据鼠标捕获推测世界。

Android 10 起在前台监听热状态，Android 11 起最多每 10 秒读取一次[当前热余量](https://developer.android.com/reference/android/os/PowerManager#getThermalHeadroom(int))。1.0 表示达到严重节流阈值，读数不可用时记为 unavailable。这些信号只用于诊断，不改变限帧、刷新率或调度策略。

GLFW 和 SDL3 的 EGL 路径共用 [ADPF](../game/host/adpf.c) 工作时间提示。目标取当帧可确认的游戏上限和有效显示节奏中更慢的一项，不对非整数比取整。没有游戏上限信号时按显示节奏估算。实际工作区间从上次交换返回到本次交换入口，扣除 GLFW 事件等待，排除交换内的提交与阻塞。该数值不代表 GPU 时间。设备不支持性能提示会话时继续使用原有呈现路径。

## 触控

Android 游戏界面使用单层全屏叠加视图 `ControlOverlayView` 统一接管多指触摸，按 `pointerId` 独立维护每根手指的归属角色（虚拟摇杆、普通按键、拖动转视角按键、主/备视角手指、菜单直传），并处理 `ACTION_POINTER_DOWN` 与 Android 13+ 单指 `FLAG_CANCELED` 隔离。游戏内支持固定/浮动虚拟摇杆与上推疾跑锁定、滑切十字键、按住动作键同步拖动转视角（`drag_look`）、左半屏防误抢视角与多指视角无缝接力；菜单界面可叠加 Shift、右键拆分、Esc 等辅助层，其余触点直传菜单路由。失焦、系统取消、鼠标模式切换或 Surface 更换时释放按键和鼠标按钮。Android 返回键映射为 Esc。 [触控模型](../../core/src/touch_controls.rs) - [多指叠加层](../java/dev/bamboo/game/ControlOverlayView.java) - [触控路由](../game/host/touch.c)

Android 的触点、鼠标、输入法和触控布局事件共用一条先进先出队列。GLFW 在游戏线程按入队顺序发送回调，合并相邻的相对视角与移动采样。同一按键可由多个来源同时按住，最后一个来源松开时才发送释放。进入或离开菜单会作废上一模式的触点和布局按键。 [事件分发](../game/host/input_dispatch.c)

上推摇杆可按住疾跑。推到引导线顶端的「跑」标记并松手会锁定前进与疾跑，再次触碰摇杆即可接管。标记默认距离摇杆中心三个半径，遇到屏幕安全区或上方按键时缩短。空间不足时仅保留按住疾跑，避免误锁。

触控布局与视角灵敏度保存在应用目录 `touch-controls.json` 中，内置「经典二指」「四指爪」「滑切十字键」三套预设。尚未保存 JSON 时可以从原有 `touch-layout.lua` 导入。启动器设置与游戏内编辑器使用同一个文件，保存时原子替换。编辑器拖动期间只更新预览，松手后生成一次撤销记录。 [布局编辑器](../java/dev/bamboo/game/ControlEditorPanel.java) - [设置页](../../ui/src/desktop/settings/controls.rs)

可编辑的原版输入框处理触摸后会调起系统键盘，Bamboo 用该触点决定需要上移多少。SDL3 游戏通过文本输入请求和区域报告位置。手动点右上角常驻输入键也能调起键盘，在世界里会先通过默认聊天键 T 打开聊天栏。键盘只改变游戏画面的显示位置，触摸坐标按同样的距离还原。游戏保管正文、光标和选区，输入法只在确认候选后提交字符。返回键收起键盘，回车交给当前游戏控件处理。 [Android 文本输入指南](https://developer.android.com/games/agdk/add-support-for-text-input)

输入键和设置齿轮独立于普通按键，按布局保存位置。输入键另存大小、形状和不透明度。齿轮打开「游戏设置」，其中「触控」可进入编辑器，也可直接调节横向和纵向灵敏度。滑动时更新当前布局的视角参数，松手时只保存变动的轴。「显示」开关性能浮窗并选择指标。「工具」提供设备信息查看和复制。F3 仍可绑定到普通按键。浮窗按需采集选中项。每秒读取游戏图层的帧率快照、按逻辑核数归一化的游戏进程 CPU 占用和常驻内存（RSS），每 10 秒读取电池温度。无法读取时显示短横线。 [游戏设置](../java/dev/bamboo/game/GameSettingsPanel.java) - [性能浮窗](../java/dev/bamboo/game/FrameRateHud.java)

## Minecraft Java Agent

Core 按客户端映射、实际渲染结构和已加载的模组选择优化路径。发现钠或高清修复时由模组管理动画图集。Bamboo 接管时保留动画时钟、重新可见时的补传和资源重载语义。各版本覆盖范围及开关由 Core 文档维护。Android 的 LWJGL 3 适配还会限制 F3 的 GPU 计时查询频率，手动性能记录仍使用游戏原有频率。 [共享渲染优化](../../core/docs/rendering-optimizations.md) · [Android Agent](../java/dev/bamboo/terrain/LauncherAgent.java) · [F3 回归](../../test/android/java/GpuHudTest.java)

## 独立验证入口

窗口与 JVM、音频回环和 glibc JNI 的构建命令、数据口径及通过条件见[游戏宿主验证](game-host-tests.md)。
