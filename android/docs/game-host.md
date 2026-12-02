# Android 游戏宿主

## 游戏音频

**播放。** 默认使用 OpenAL Soft 的 Oboe 播放后端。AAudio 输出流无法打开时，Oboe 尝试 OpenSL ES。OpenAL Soft 的独立 OpenSL 后端也随包提供。游戏播放流请求低延迟、游戏用途和独占模式。Android 可以授予共享流，独占打开失败时以相同格式重试共享。默认采用设备采样率，应用指定其他采样率时允许 Oboe 以中等质量转换。 [OpenAL 构建](../../scripts/android/openal/build.sh) · [Android 低延迟音频指南](https://developer.android.com/games/sdk/oboe/low-latency-audio?hl=zh-cn)

AAudio 低延迟输出按当前设备的 burst 大小设置双缓冲。支持欠载计数时，控制线程使用 Oboe 的 `LatencyTuner` 在欠载后逐个 burst 增加缓冲，最多到该流容量。停止播放时停止检查，重建流时重新协商。显式设置的 OpenAL `period_size` 或 `periods` 优先。音频回调只负责混音。 [播放适配](../third_party/openal/oboe-playback.patch) · [Oboe 调节器](https://github.com/google/oboe/blob/1.11.2/src/common/LatencyTuner.cpp)

Oboe 的 OpenSL ES 后端从 Android `AudioManager` 取得内置输出的默认采样率和每个 burst 的帧数，缺失的属性分别沿用 Oboe 默认值。AAudio 使用打开后的流参数。外接耳机和蓝牙的实际缓冲可能更大。 [Oboe 接入指南](https://github.com/google/oboe/blob/main/docs/GettingStarted.md#obtaining-optimal-latency) · [流参数与生命周期](https://github.com/google/oboe/blob/main/docs/FullGuide.md)

**录音。** 模组首次打开随包 OpenAL 的录音设备时，由前台游戏 Activity 请求麦克风权限。授权后同一次调用继续打开设备，拒绝时向调用方返回设备不可用。同一会话的自动重试复用权限结果。普通音效播放无需麦克风权限。 [OpenAL 录音入口](../third_party/openal/capture-permission.patch) · [权限处理](../java/dev/bamboo/game/CapturePermission.java)

## 进程和资源

启动器向 `GameActivity` 传递运行时、游戏目录、classpath 和 JVM 参数。
`GameActivity` 在独立的 `:game` 进程中通过 NativeActivity 启动 Android OpenJDK，
并将退出结果交回启动器。[Java 入口](../java/dev/bamboo/game/GameActivity.java) - [Rust 启动接口](../../core/src/minecraft/launch/android.rs) - [原生宿主](../game/host/)

共用游戏文件和实例分别位于应用专属外部目录下的 `minecraft/` 和 `instances/`。
应用内部目录保存离线账户、设置和解包后的运行时。随包 JRE 的归档摘要由
[运行时清单](../third_party/android-openjdk/runtimes.sha256)定义。新建 Android 游戏目录时
初始化原生分辨率、视距、模拟距离和画质，已有 `options.txt` 随实例使用。

## 原生库装载

- Android 上，使用 LWJGL 3.1.6、3.2.x 或 3.3.1–3.3.2 的 GLFW 客户端共用
  3.3.3 的 Java 绑定和 ARM64 原生库。启动器安装时下载并校验对应的 Java JAR，
  宿主在启动目录中把 APK 的原生库映射为 JVM 需要的名称。
  3.4.1 和 3.4.3 各有自己的核心库，两者共用 FreeType。Minecraft 26.3 使用
  3.4.3 和 Bamboo 的 SDL3 视频后端。SDL3 与 GLFW 共用 Android 窗口、触控和 EGL 宿主。
  [原生库清单](../../scripts/android/prepare-lwjgl-natives.py)
- MobileGL 在 DirectGLES 后端通过 EGL 向 `ANativeWindow` 提交画面。
  来源、校验值和补丁由[第三方构建输入](../third_party/README.md)与
  [宿主构建脚本](../../scripts/android/build-probe.sh)维护。
- Android 启动器默认打包 LWJGL 2 的 Java 绑定、硬件适配和 ARM64 原生库。旧版
  客户端经 Bamboo 的 GLFW 适配使用 MobileGL 和 [Zig OpenGL 兼容层](lwjgl2-compat.md)。
  创建和启动实例时按版本资料验证支持的 LWJGL 配置。

JNA 保留游戏依赖中的 Java JAR，按该版本声明的原生 ABI 加载 Android dispatch。
3.4.0 从上游源码构建，复用 LWJGL 构建的 ARM64 libffi，5.1、6.1 和 7.0 使用上游 Android 原生库。
硬件信息来自 Android 系统属性和 EGL 驱动查询。OSHI 适配应用于校验匹配的 `oshi-core-6.4.5.jar` 和
`oshi-core-6.6.5.jar`。[硬件适配](../java/dev/bamboo/game/AndroidHardware.java)

## 原生 Vulkan

从 Minecraft 26.2 正式版起，启动页的「图形兼容性」和实例的启动记录会显示 Android 系统 Vulkan
加载器枚举出的显卡、驱动信息及能力检查结果。预检按游戏版本核对设备扩展、功能位和同时支持图形与计算的队列族。呈现支持在接入真实游戏 Surface 后验收。此阶段只采集诊断，启动继续走现有渲染器。旧版本跳过此项检查。

原版 26.2 需要 Vulkan 1.2、`VK_KHR_dynamic_rendering`、`VK_KHR_push_descriptor`、`VK_KHR_synchronization2`、`VK_EXT_vertex_attribute_divisor`、`VK_KHR_swapchain` 和对应的必需功能位。26.3 Snapshot 4 加入 `drawIndirectFirstInstance`，Snapshot 6 起线框功能 `fillModeNonSolid` 为可选。26.4 Snapshot 1 至 Pre-Release 1 的必需清单已移除动态渲染和 push descriptors。更新版本先沿用最近核对的清单做预检。

V2239A（Android 13，Mali-G78）满足 Vulkan 1.3，26.2 预检会列出缺少的扩展和功能位，包括 `VK_KHR_push_descriptor`、`VK_EXT_vertex_attribute_divisor`、`multiDrawIndirect` 和 `fillModeNonSolid`。

- [ ] 接入原生 Vulkan。让 Android GLFW 通过 `ANativeWindow` 创建 Vulkan Surface，并验证呈现队列与交换链。
- [ ] 在满足游戏及宿主要求的真机上验证原版 26.2 的启动、Surface 重建和回退。启动记录显示实际使用的渲染器与回退原因。

## Surface 生命周期

暂停与焦点独立维护。Activity 在进入暂停回调时撤销当前窗口的提交资格。
失焦时释放按键并丢弃排队的触控。Surface 代际在宿主锁内登记，EGL 绑定、解绑和交换由渲染线程执行。

渲染线程在下一次渲染边界解绑旧 EGL Surface 后等待恢复。返回前台时，将现有上下文绑定到
当前窗口并重新应用游戏请求的交换间隔。进入 EGL 交换前校验绑定版本，跨暂停或退役的旧帧会丢弃。
NativeActivity 的销毁回调在渲染线程归还窗口引用后确认退役。已进入驱动的 EGL 调用仍须返回，
渲染线程才能完成解绑。当前绑定出现 `EGL_BAD_SURFACE` 时允许一次重绑，
持续失败或上下文丢失会结束游戏会话。[窗口与 EGL 状态](../game/host/window.c)

`BAMBOO_SURFACE_FIRST_SWAP` 表示当前绑定首次成功完成 EGL 交换。
实际首帧显示时间取对应游戏图层的呈现时间戳。[帧同步与观测](frame-pacing.md)

## 触控

GLFW 捕获鼠标时，触摸移动转换为相对位移，越过 2 dp 阈值后从落点计算首段位移。
鼠标可见时，350 ms 内的短按在松手时发出左键点击，达到 350 ms 或移动超过
4 dp 时发出左键按下并进入拖动。手势由起始手指 ID 持有。
松手、鼠标模式切换、失焦、系统取消或 Surface 更换时清理按键状态。[触控路由](../game/host/touch.c)

游戏捕获鼠标时，左下角显示 WASD。每个按钮保持对应按键，松手或手势取消时释放。
按住移动键时，可以用另一指在游戏画面上转动视角。失焦、进入菜单或更换 Surface
会清理移动键。Android 返回键和返回手势将一次 Esc 按下和松手交给游戏处理。

## 游戏文本输入

受支持的原版文本框处理触摸后会调起系统键盘，Bamboo 用该触点决定需要上移多少。SDL3 游戏通过文本输入请求和区域报告位置。手动点「输入」也能调起键盘，在世界里会先通过默认聊天键 T 打开聊天栏。键盘只改变游戏画面的显示位置，触摸坐标按同样的距离还原。游戏保管正文、光标和选区，输入法只在确认候选后提交字符。返回键收起键盘，回车交给当前游戏控件处理。 [Android 文本输入指南](https://developer.android.com/games/agdk/add-support-for-text-input)

## Minecraft Java Agent

图集 Agent 在确认客户端摘要和实际 classpath 后安装绘制和上传钩子。各版本只跳过确认不可见的动画更新，沿用游戏的动画时钟和各级 mip 更新。重新可见时补当前帧，资源重载使旧图集状态失效。无法可靠判断可见性时沿用游戏的更新路径。[共用入口](../../core/java/dev/bamboo/atlas/AtlasAgent.java)

- **LWJGL 2** 从图集更新、模型烘焙和区块提交识别动画与可见性。显示列表和 VBO 使用各自的绘制入口，在需要时调用原版关键帧上传或插值。支持 VBO 的旧版实例缺省选择 VBO。`-Dbamboo.terrain.stats=true` 输出延后和补传计数。[渲染结构识别](../java/dev/bamboo/legacy/LegacyAtlasLayout.java)
- **LWJGL 3** 用官方客户端映射和实际渲染结构定位图集、动画和可见区块。批量绘制图集保留首轮更新，让各级 mip 共用每帧的可见性判断。`-Dbamboo.terrain=off` 使用游戏原有的图集更新，`-Dbamboo.terrain.stats=true` 可输出绘制统计。[图集接入](../java/dev/bamboo/terrain/LauncherAgent.java) - [渲染结构识别](../java/dev/bamboo/terrain/AtlasPatch.java)
- **LWJGL 3 的 F3 GPU 查询** 原版、Fabric、Quilt 和 NeoForge 的客户端通过字节码结构验证后，HUD 每秒最多发起一次 GPU 时间查询，两次测量之间显示最近的读数。手动性能记录使用游戏原有频率。[独立测试](../../test/android/java/GpuHudTest.java)

发现钠或高清修复时，逐纹理和批量图集都由模组与游戏处理。钠的「仅动画可见纹理」开关由钠自行处理。只有加载器或其他模组时，Bamboo 仍可按渲染结构启用动画优化。[模组检查](../../core/java/dev/bamboo/atlas/AtlasMods.java)

1.21.4 的实验区域索引合并由 `-Dbamboo.terrain=on` 启用。限帧截止补偿由 `FrameLimiter` 实现。

## 独立验证入口

从仓库根目录构建探针。`surface` 使用 LWJGL 3.4.1 运行触控变色测试，
`vanilla` 使用 LWJGL 3.3.3 启动 Minecraft 1.21.4 试玩模式。

```sh
bash scripts/android/build-probe.sh target/android-game-qa surface
bash scripts/android/build-probe.sh target/android-game-qa vanilla
```

两种探针共用 `com.eurya0x13.bamboo.launcher.gameprobe` 和 `dev.bamboo.game.GameActivity`。
将 Android Java 21 解包到探针私有 `files/java21/`，确保存在 `lib/server/libjvm.so`。
`surface` 从 `files/` 读取 `probe.jar`、`lwjgl.jar` 和 `lwjgl-glfw.jar`，
后两者可从构建输出的 `lwjgl/` 获取并去掉文件名中的版本号。
`vanilla` 从 `files/minecraft/` 读取客户端、资源和依赖，由 `classpath.txt`
提供一行冒号分隔的 JAR 路径，相对路径以该目录为基准并以换行结束。
宿主事件写入 Logcat 的 `BambooGame`，Java 输出写入 `java-output.log`。

### glibc-worker

提供本地 glibc-worker 源码目录即可构建独立的 HotSpot/JNI 验证宿主。
版本及 Java 归档、JVM 和 JNI 相关摘要以 [JVM 制品锁](../game/glibc-worker/jvm-profile.toml)为准。

```sh
cargo build-platform android PATH_TO_VALIDATION PATH_TO_GLIBC_WORKER
```

该宿主以应用 UID 由 `linker64` 启动，在装载 JVM 前初始化信号路由，并在同一线程
执行 JNI 验证。随包 ARM64 Java 8、17、21、25 各有一份 profile。宿主按实际启动的 Java
版本选择，SDK 在安装 JNI 适配器前核对 `libjava.so` 和 `libjvm.so` 的 SHA-256。
解包要验证的随包 JRE，并将 APK 中的 `assets/game/glibc-worker-native.jar`
放入应用私有 `files/` 后，以应用 UID 执行下列命令。`native`、`jre`、`files`
分别为安装后的原生库目录、JRE 根目录和应用私有文件目录，均使用绝对路径。

```sh
jre_lib="$jre/lib"
if [ -d "$jre_lib/aarch64" ]; then
    jre_lib="$jre_lib/aarch64"
fi
LD_LIBRARY_PATH="$jre_lib/server:$jre_lib:$native" \
    /system/bin/linker64 "$native/libbamboo_glibc_host.so" \
    "$jre" "$native" "$files" "$files/glibc-worker-native.jar"
```

检查 `BAMBOO_GLIBC_BOOTSTRAP` 与 `glibc-worker.log` 中的 `BAMBOO_GLIBC_START`，核对所选 profile。
`BAMBOO_GLIBC_LZ4_OK` 表示 Linux ARM64 LZ4 JNI 压缩和解压校验成功。
V2239A 上的同一验证 APK 已通过四份随包 JRE 的校验。
