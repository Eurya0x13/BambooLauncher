# Android 游戏宿主

启动器把运行时、游戏目录、classpath 和 JVM 参数交给 `GameActivity`。它在独立的 `:game` 进程中启动 Android OpenJDK，提供窗口、输入、原生库和音频，游戏退出后将结果交回启动器。 [启动参数](../../crates/launch/src/minecraft/launch/android.rs) · [GameActivity](../java/dev/bamboo/game/GameActivity.java) · [原生入口](../game/host/launch.c)

## 进程和资源

共用游戏文件和实例分别使用 `minecraft/` 和 `instances/`。应用私有目录保存账户、设置和解包的运行时。创建游戏目录时初始化分辨率、视距、模拟距离和画质，已有实例沿用自己的 `options.txt`。随包 JRE 使用 BambooJDK 8、17、21 和 25，仅打包 ARM64 归档并校验 SHA-256。解包路径含归档摘要，升级后会使用新目录。 [Android 目录](../../crates/platform/src/android.rs) · [BambooJDK 发布](https://github.com/Eurya0x13/BambooJDK/releases) · [运行时校验](../../scripts/android/prepare-runtimes.py)

## 后台内存回收

游戏窗口停止显示 350 ms 后，宿主请求一次 JVM 回收，200 ms 后尝试清理已加载的原生分配器。
窗口重新可见会取消尚未开始的步骤。已发出的 GC 请求由 JVM 处理，连续请求至少间隔 15 秒。
[回收任务](../game/host/game_trim.c) 在游戏退出时先停止，再结束 guest 会话。

主动换页默认开启，可在启动游戏前设置 `debug.bamboo.game_pageout=0` 关闭。
原生分配器清理结束 500 ms 后，宿主从 `/proc/self/smaps` 选择 RSS 至少为 256 KiB 的
私有可写映射。`[heap]`、Scudo、libc_malloc 和 jemalloc 的最小映射为 256 KiB，
无名映射的最小值为 2 MiB。

无名映射若紧接在不超过 64 KiB 的 `---p` 保护区之后，且自身不超过 16 MiB，
宿主按疑似线程栈跳过。这覆盖了 glibc-worker 的 2 MiB 借用执行栈及其下方的一页保护区。
独立的 256 KiB 线程描述符和 TLS 存储由大小门槛过滤。相邻映射合并后，栈和 TLS
未必能从映射边界识别。

宿主按最多 4 MiB 分片发出 `MADV_PAGEOUT` 建议，每片前检查窗口是否仍在后台。
`BAMBOO_GAME_PAGEOUT` 中的 `resident_bytes` 为候选映射的驻留量，
`advised_bytes` 为内核接受建议的地址范围大小。实际换出量需结合进程的 SwapPss 变化观察。

## 原生库装载

| 接口 | 宿主如何提供 |
| --- | --- |
| LWJGL 2 | 随包的 Java 绑定和 ARM64 原生库通过 Bamboo 的 GLFW 与 Zig 兼容层调用所选的 OpenGL 渲染器。 [旧版 GL 接口](lwjgl2-compat.md) |
| LWJGL 3 | GLFW 客户端的 3.1.6、3.2.x 和 3.3.1–3.3.2 共用 3.3.3 绑定。3.4.1 与 3.4.3 各用对应核心库，共用 FreeType。26.4 的 `3.4.3-mojang` 保留原版 Java 绑定，与 26.3 共用 3.4.3 的 SDL3 原生库。构建时按 LWJGL 绑定核验 Shaderc 中的 SPIRV-Tools 导出，确保游戏能校验着色器。 [原生库清单](../../scripts/android/prepare-lwjgl-natives.py) |
| JNA 与硬件信息 | 保留游戏的 JNA JAR，按声明的 ABI 提供 Android dispatch。3.4.0 从源码构建并复用 ARM64 libffi。5.1、6.1、7.0 使用上游原生库。OSHI 适配校验目标 JAR，CPU 和图形信息分别取自 Android 系统与 EGL 驱动。 [硬件适配](../java/dev/bamboo/game/AndroidHardware.java) |

## glibc 模组兼容

游戏宿主先用 `GuestLibraries` 准备 GNU 库别名和网络、NIO 信号注册，再由 HotSpot 的 `JNIEnv` 调用 `libjava.so` 的 `BambooJDK_StartGuestV1`。BambooJDK 处理 `SIGCHLD` 初始化并管理生命周期线程。模组 JNI 在调用线程上执行，使用 VM 的环境与句柄、独立的 GNU 栈和逻辑 TLS。SDK 保护 ARM64 的 x18。Android 原生库继续由 bionic 装载。 [JNI 桥](../game/glibc-worker/bridge.c)

游戏主入口返回后，宿主释放调用线程的 Guest 上下文并请求 `DestroyJavaVM` 在 Java 关闭钩子结束后停止 Guest。仍有活动调用或已加载的库时，SDK 可以拒绝停止。桥接库保留到游戏进程退出。`System.exit` 不经过这条销毁路径。 [原生入口](../game/host/launch.c) · [宿主生命周期](../java/dev/bamboo/game/GlibcWorker.java)

普通 APK 按 [SDK 清单](../../scripts/android/glibc-worker/stage-sdk.py) 打包 GNU loader、glibc 和 GNU C++ 运行库。LZ4、Snappy 和 Zstd JNI 使用实例 JAR 中的原始库。SQLite JDBC 优先使用自带的 Android 库。缺少对应资源且用户未指定库路径时，启动器将同一 JAR 的 Linux ARM64 库解到本次临时目录，通过驱动的 `lib.path` 加载。

**模组自带库。** 启动器扫描当前类路径选中的 Maven 库、加载器可识别的模组及其嵌套 JAR，登记 Linux ARM64 JNI 库的 SHA-256 和长度。worker 只从本次启动的私有临时目录打开匹配文件，复核文件描述符后直接加载，不另存副本。自定义临时目录不启用此功能。 [实例扫描](../../crates/launch/src/minecraft/launch/guest/mod.rs) · [会话交接](../java/dev/bamboo/game/GuestModImages.java)

**外部依赖。** 启动器按 ELF 的 `DT_NEEDED` 和符号版本解析依赖。随包运行库缺失的 SONAME 仅从 [Debian ARM64 锁定清单](../../crates/launch/src/minecraft/launch/guest/debian.tsv) 匹配。下载器核对软件包和库文件摘要，只提取指定文件，不执行安装脚本。`glibc-guest/dependencies/<SHA-256>/<SONAME>` 跨实例复用，每次只追加当前实例需要的目录。未知库或版本不匹配会记入启动日志。运行时按名称调用 JNA 或 `dlopen` 的库不在扫描范围。

维护者可用 `python3 scripts/android/glibc-worker/debian-index.py <Debian 归档公钥环>` 重新生成清单。脚本核验 trixie 发行签名和归档签名。使用新的索引时先移走 `target/debian-arm64/InRelease`。正常构建和游戏启动均不下载仓库索引。

运行 `scripts/android/glibc-worker/test-images.sh <SDK>` 可独立检查会话交接。生成 Debian 清单后，追加两个参数 `<glibc-worker-native.jar> <Simple Voice Chat 2.6.22 Fabric 1.20.1 JAR>` 可运行含联网下载的集成测试。

## 游戏音频

**播放。** 默认使用 OpenAL Soft 的 Oboe 播放后端。AAudio 输出流无法打开时，Oboe 尝试 OpenSL ES。OpenAL Soft 的独立 OpenSL 后端也随包提供。游戏播放流请求低延迟、游戏用途和独占模式。Android 可以授予共享流，独占打开失败时以相同格式重试共享。默认采用设备采样率，应用指定其他采样率时允许 Oboe 以中等质量转换。 [OpenAL 构建](../../scripts/android/openal/build.sh) · [Android 低延迟音频指南](https://developer.android.com/games/sdk/oboe/low-latency-audio?hl=zh-cn)

AAudio 低延迟输出按当前设备的 burst 大小设置双缓冲。支持欠载计数时，控制线程使用 Oboe 的 `LatencyTuner` 在欠载后逐个 burst 增加缓冲，最多到该流容量。停止播放时停止检查，重建流时重新协商。显式设置的 OpenAL `period_size` 或 `periods` 优先。音频回调只负责混音。 [播放适配](../third_party/openal/oboe-playback.patch) · [Oboe 调节器](https://github.com/google/oboe/blob/1.11.2/src/common/LatencyTuner.cpp)

Oboe 的 OpenSL ES 后端从 Android `AudioManager` 取得内置输出的默认采样率和每个 burst 的帧数，缺失的属性分别沿用 Oboe 默认值。AAudio 使用打开后的流参数。外接耳机和蓝牙的实际缓冲可能更大。 [Oboe 接入指南](https://github.com/google/oboe/blob/main/docs/GettingStarted.md#obtaining-optimal-latency) · [流参数与生命周期](https://github.com/google/oboe/blob/main/docs/FullGuide.md)

**录音。** 模组首次打开随包 OpenAL 的录音设备时，由前台游戏 Activity 请求麦克风权限。授权后同一次调用继续打开设备，拒绝时向调用方返回设备不可用。同一会话的自动重试复用权限结果。普通音效播放无需麦克风权限。 [OpenAL 录音入口](../third_party/openal/capture-permission.patch) · [权限处理](../java/dev/bamboo/game/CapturePermission.java)

## Surface 生命周期

GLFW 和 SDL3 共用 Android 原生窗口。MobileGL 的 DirectGLES 通过 EGL 提交至 `ANativeWindow`。Zink 通过独立的 [Mesa EGL 平台](../third_party/zink/platform_bamboo.c) 将窗口交给 Kopper，后者管理 Vulkan 交换链。SDL3 的原生 Vulkan 路径通过 `vkCreateAndroidSurfaceKHR` 创建 Surface。驱动可自动选择或手动指定。自动模式在系统能力不足时，根据设备选择 Adreno 的 Turnip 或 Mali 的 PanVK。LWJGL 和 SDL3 共用选定的加载器，窗口和交换链仍由 Android 管理。 [EGL 窗口](../game/host/window.c) · [SDL3 视频后端](../game/sdl3/video.c) · [Vulkan 能力要求](../../crates/launch/src/minecraft/launch/graphics.rs) · [随包 Vulkan 驱动](README.md#随包-vulkan-驱动)

Zink 保留 OpenGL 的窗口坐标，由 Android 合成器旋转画面。此时 [Android WSI](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp#2572) 可能每帧返回 `VK_SUBOPTIMAL_KHR`。Kopper 对照[交换链创建时的方向和尺寸](../third_party/zink/bamboo_wsi.h)，仅在旋转条件未变、尺寸一致且仍支持恒等变换时复用。取图过期和窗口替换仍按原路径处理。

Activity 暂停时撤销当前窗口的提交资格，失焦时释放按键和触控。渲染线程按 Surface 代际绑定 EGL，在帧边界解绑退役窗口。恢复后重新应用交换间隔，丢弃旧绑定的帧。当前绑定遇到 `EGL_BAD_SURFACE` 时尝试一次重绑，持续失败或上下文丢失会结束会话。

`BAMBOO_SURFACE_FIRST_SWAP` 标记该绑定首次成功交换。实际上屏时间取自游戏图层的呈现时间戳。 [帧同步与观测](frame-pacing.md) · [启动画面交接](startup-progress.md)

## 游戏模式与性能提示

[GamePerformanceManager](../java/dev/bamboo/game/GamePerformanceManager.java) 只跟踪真实游戏会话。Android 12 起在恢复前台时读取系统游戏模式，保留系统的 [Game Mode 干预](https://developer.android.com/games/optimize/adpf/gamemode/gamemode-api)。Android 13 起通过 [GameState](https://developer.android.com/reference/android/app/GameState) 分别报告游戏场景和加载状态。初次加载持续到启动交接，暂停或退出时清除提示，返回前台后读取最新状态。

现代客户端沿用 [启动映射](../java/dev/bamboo/terrain/StartupPatch.java)，根据唯一的 ClientLevel 字段赋值判断世界是否挂载。世界内按可中断游戏上报，卸载后回到菜单。客户端或 Gui 的加载遮罩单独标记资源重载。宿主复用前台控件刷新读取最新快照，短于采样周期的变化可能合并。缺少可信结构时保留未知状态，不根据鼠标捕获推测世界。

Android 10 起在前台监听热状态，Android 11 起最多每 10 秒读取一次[当前热余量](https://developer.android.com/reference/android/os/PowerManager#getThermalHeadroom(int))。1.0 表示达到严重节流阈值，读数不可用时记为 unavailable。热余量仅用于诊断。闭环调度使用系统热等级，达到 MODERATE 时优先收紧区块构建、编译与高负载后台线程，达到 SEVERE 时收紧所有可调后台线程。暂停时清除热等级，不改变限帧和刷新率。

EGL 和原生 Vulkan 共用 [ADPF](../game/host/adpf.c) 会话。EGL 取可确认的游戏上限和显示节奏中较慢的一项，Vulkan 优先取投票目标，其次取同分辨率峰值，最后取当前显示周期。仅统计上次呈现返回至本次提交入口的工作，扣除 GLFW 和 SDL 事件等待。支持工作时长拆分时另报渲染线程 CPU 时间，不把阻塞推算为 GPU 时间。仅明确的菜单场景请求省电，进世界、换维度和恢复前台时通知负载变化。缺少可选接口时保留基础上报。

[线程调度](../game/host/thread_sched.c) 默认让系统为渲染和提交线程选核。有独立超大核时，服务器、编译和并发 GC 线程优先使用其余核心。闭环每 500 ms 采样一次。渲染排队占比连续两窗达到 8%（MODERATE 起为 6%）后限制高负载后台线程，连续三窗不高于 4% 后解除竞争限制。平滑帧工作时间超预算时，进入和退出阈值分别降至 4% 和 2%。未知线程仅在高负载时参与温控。设备无 ADPF 会话时仍可采样。只有能恢复原优先级时才临时调低优先级。

下列开关在游戏进程启动前设置，环境变量优先于同名用途的 Android 属性。

| 环境变量 | Android 属性 | 默认值 | 用途 |
| --- | --- | --- | --- |
| `BAMBOO_CLOSED_LOOP_SCHED` | `debug.bamboo.closed_loop_sched` | 1 | 设为 0 关闭竞争与温控联动，保留原区块构建负载策略 |
| `BAMBOO_SCHED_LEGACY` | `debug.bamboo.sched_legacy` | 0 | 恢复旧绑核、GC 和基础 EGL 上报 |
| `BAMBOO_RENDER_HIGH_AFFINITY` | `debug.bamboo.render_high_affinity` | 0 | 单独恢复渲染和提交线程的大核绑定 |
| `BAMBOO_GC_NON_PRIME` | `debug.bamboo.gc_non_prime` | 1 | 允许并发 GC 使用非超大核 |
| `BAMBOO_ADPF_VULKAN` | `debug.bamboo.adpf_vulkan` | 1 | 原生 Vulkan 工作时间上报 |
| `BAMBOO_ADPF_MODERN` | `debug.bamboo.adpf_modern` | 1 | 工作时长拆分、省电偏好和负载重置 |
| `BAMBOO_FIXED_SOURCE` | `debug.bamboo.fixed_source` | 1 | 非零帧率投票优先请求固定源，调用失败时回退默认兼容模式 |

## 触控

Android 游戏界面使用全屏输入层 `ControlOverlayView` 统一接管多指触摸，按 `pointerId` 独立维护每根手指的归属角色（虚拟摇杆、普通按键、拖动转视角按键、主/备视角手指、菜单直传），并处理 `ACTION_POINTER_DOWN` 与 Android 13+ 单指 `FLAG_CANCELED` 隔离。游戏内支持固定/浮动虚拟摇杆与上推疾跑锁定、滑切十字键、按住动作键同步拖动转视角（`drag_look`）、左半屏防误抢视角与多指视角无缝接力；菜单界面可叠加 Shift、右键拆分、Esc 等辅助层，其余触点直传菜单路由。失焦、系统取消、鼠标模式切换或 Surface 更换时释放按键和鼠标按钮。Android 返回键映射为 Esc。 [触控模型](../../crates/controls/src/touch_controls.rs) - [多指叠加层](../java/dev/bamboo/game/ControlOverlayView.java) - [触控路由](../game/host/touch.c)

Android 的触点、鼠标、输入法和触控布局事件共用一条先进先出队列。GLFW 在游戏线程按入队顺序发送回调，合并相邻的相对视角与移动采样。同一按键可由多个来源同时按住，最后一个来源松开时才发送释放。进入或离开菜单会作废上一模式的触点和布局按键。 [事件分发](../game/host/input_dispatch.c)

上推摇杆可按住疾跑。推到引导线顶端的「跑」标记并松手会锁定前进与疾跑，再次触碰摇杆即可接管。标记默认距离摇杆中心三个半径，遇到屏幕安全区或上方按键时缩短。空间不足时仅保留按住疾跑，避免误锁。

触控布局与视角灵敏度保存在应用目录 `touch-controls.json` 中，内置「经典二指」「四指爪」「滑切十字键」三套预设。尚未保存 JSON 时可以从原有 `touch-layout.lua` 导入。启动器设置与游戏内编辑器使用同一个文件，保存时原子替换。编辑器拖动期间只更新预览，松手后生成一次撤销记录。 [游戏内面板](../../ui/src/controls_editor.rs) - [设置页](../../ui/src/desktop/settings/controls.rs)

从启动器打开的[布局编辑器](../../ui/src/controls_editor.rs)使用 GPUI。
非导出的 `LayoutEditorActivity` 在 `:editor` 独立进程启动同一个原生库，
只处理系统窗口、文档选择、分享和返回。不要在启动器进程内初始化第二个 AndroidApp。
编辑器只在明确保存时落盘并通知启动器刷新。丢弃更改、试按或手势取消不写入设置。
游戏进程通过 [GPUI Host](../launcher/game.rs) 复用同一编辑器和启动器的设置组件。
[GamePanel](../java/dev/bamboo/game/GamePanel.java) 在不可聚焦的弹窗里提供第二个透明
Surface。Minecraft 继续持有原窗口。进入面板先释放操作层按键，关闭时取消触点，
等待渲染线程释放面板 Surface。重新进入时复用 GPUI 应用并创建新的设置会话。
正常游戏也由这个 Host 绘制虚拟按键、摇杆与疾跑标记。
`ControlOverlayView` 保留触摸命中、按键路由和取消处理，只在显示状态变化时发送快照。
GPUI 按原生命中区域绘制，渲染端合并尚未消费的快照，避免阻塞游戏输入。

「游戏设置 → 触控」提供可选的陀螺仪瞄准，默认关闭，灵敏度范围为 10% 至 300%。
只有游戏在前台、场景为世界且视角已捕获时才订阅传感器。打开菜单、背包、
聊天或设置会停止采样，恢复时重新建立时间基准。没有陀螺仪时禁用开关。
[传感器生命周期](../java/dev/bamboo/game/GameGyroscope.java) ·
[方向与积分](../java/dev/bamboo/game/GyroLook.java)

实例单独绑定布局时，保存只把编辑中的方案应用到当前游戏，保留全局方案选择。
默认按键和恢复预设统一从[内置布局](../res/raw/control_presets.json)读取。


点击可编辑的原版输入框会调起系统键盘。SDL3 的文本输入区域用于定位，菜单自动聚焦不会弹出键盘。手动点右上角输入键也能调起键盘，在世界里会先通过默认聊天键 T 打开聊天栏。

键盘显示时，左上角的 Tab 用于补全，右上角的 ↑、↓ 用于切换历史记录。停靠键盘遮住输入位置时，游戏画面上移，触摸坐标按同样的距离还原。浮动键盘保持画面原位。游戏保管正文、光标和选区，输入法只在确认候选后提交字符。返回键收起键盘，回车交给当前游戏控件处理。 [Android 文本输入指南](https://developer.android.com/games/agdk/add-support-for-text-input)

输入键和设置齿轮的位置随布局保存，输入键还可调整大小、形状和不透明度。
[游戏设置](../../ui/src/android/game.rs) 的「触控」可以打开编辑器和调节视角灵敏度。
拖动时预览数值，松手后由 [Rust 配置模块](../../crates/controls/src/touch_controls/persistence.rs)
在后台只更新当前方案发生变化的轴。读到坏文件、同一轴已在别处修改或写入失败时，
保留原文件并回退未保存的值。手柄和编辑器共用[按键目录](../../ui/src/control_binding.rs)。

「显示」控制性能浮窗及六个指标。Android [采样器](../java/dev/bamboo/game/FrameRateHud.java)
每秒按需读取游戏图层的帧率快照、按逻辑核数归一化的游戏进程 CPU 占用和常驻内存，
每 10 秒读取电池温度。[GPUI 浮窗](../../ui/src/android/game/hud.rs) 在实时操作层上方显示读数，
缺失值显示短横线。聊天期间只保留浮窗，触摸直接交给输入法和游戏。

「工具」提供设备信息查看与复制。F3 仍可绑定到普通按键。
[日志预览](../../ui/src/game_log.rs) 在后台读取当前游戏目录下的 `logs/latest.log` 末尾
最多 16 KiB，拒绝重定向到其他位置的链接。关闭或重新打开时丢弃上一次读取的结果。

## Minecraft Java Agent

Android 的 Java Agent 处理输入法、启动进度、窗口和帧同步适配。旧版 LWJGL 复制线程 JNI 表时，[按运行时补齐槽位](../java/dev/bamboo/terrain/LwjglJniTable.java)，让渲染线程在保留 OpenGL 能力的同时调用 GNU JNI 库。LWJGL 3 下 F3 的 GPU 计时查询限制为每秒一次，手动性能记录仍使用游戏原有频率。图集和场景绘制由游戏或模组负责。 [Android Agent](../java/dev/bamboo/terrain/LauncherAgent.java) · [F3 回归](../../test/android/java/GpuHudTest.java)

## 独立验证入口

窗口与 JVM、音频回环和 glibc JNI 的构建命令、数据口径及通过条件见[游戏宿主验证](game-host-tests.md)。
