# Android 游戏宿主验证

## 窗口与 JVM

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

## OpenAL 播放

先运行独立测试，再构建和安装音频探针。普通入口对照 OpenSL 和 Oboe。以下 Activity 只对照 Oboe 缓冲，A 请求 1920 帧，B 使用游戏的自适应策略。两组使用同一份原生库，各自运行在独立进程。

```sh
bash scripts/android/openal/test.sh
bash scripts/android/openal/build-probe.sh target/openal-qa /path/to/validation.jks
adb install -r target/openal-qa/Bamboo-OpenAL-latency-qa.apk
adb shell am start -n 'dev.bamboo.audioqa/.ProbeActivity\$BufferBaseline'
```

在安静环境保持相同音量和输出路由，点击开始并选择一次性麦克风权限。每组在 24 个同时混音的声源上播放 12 个短音，用内置麦克风的 48 kHz 输入与单调时钟时间戳计算回环延迟。录音在内存中匹配。界面显示延迟中位数和有效短音数，`adb logcat -s BambooAudioQA` 输出逐次数据。这个测量包含扬声器、声学传播和拾音路径。

验证游戏包时，使用默认配置构建启动器，进入单人世界并触发游戏音效。用游戏日志确认 OpenAL 设备，用 `adb shell dumpsys media.metrics` 核对同一条游戏播放轨的采样率、实际共享模式、burst、活动缓冲和欠载。设备探测流也会出现在系统日志中，按用途和启动事件识别实际播放流。 [游戏宿主音频策略](game-host.md#游戏音频)

验证 Oboe 的 OpenSL ES 路径时，从独立目录构建下列探针。A 使用 Oboe 内置默认值，B 使用 `AudioManager` 提供的内置输出参数。先核对两组显示的实际 API，再比较每个 burst 的帧数和回环延迟。省略构建参数 `opensles` 可在同一台设备验证自动选择的 API。

```sh
bash scripts/android/openal/build-probe.sh target/openal-opensles-qa /path/to/validation.jks opensles
adb install -r target/openal-opensles-qa/Bamboo-OpenAL-latency-qa.apk
adb shell am start -S -n 'dev.bamboo.audioqa/.ProbeActivity\$RouteBaseline'
```

## glibc-worker 的 LZ4 回归

提供本地 glibc-worker 源码目录即可构建独立的 HotSpot/JNI 验证宿主。
版本及 Java 归档、JVM 和 JNI 相关摘要以 [JVM 制品锁](../game/glibc-worker/jvm-profile.toml)为准。

```sh
cargo build-platform android PATH_TO_VALIDATION PATH_TO_GLIBC_WORKER
```

该宿主以应用 UID 由 `linker64` 启动，在装载 JVM 前初始化信号路由，并在同一线程
执行 JNI 验证。随包 ARM64 Java 8、17、21、25 各有一份 profile。宿主按实际启动的 Java
版本选择，SDK 在安装 JNI 适配器前核对 `libjava.so` 和 `libjvm.so` 的 SHA-256。
解包要验证的随包 JRE，并将 APK 中的 `assets/game/glibc-worker-native.jar`、
`assets/tests/glibc/glibc-worker-probe.jar` 和 `assets/tests/glibc/lz4-java-1.8.0.jar`
放入应用私有 `files/` 的同一目录。测试从原始 LZ4 JAR 读取 Java 类和 ARM64 库。
以应用 UID 执行下列命令。`native`、`jre`、`files`
分别为安装后的原生库目录、JRE 根目录和应用私有文件目录，均使用绝对路径。

```sh
jre_lib="$jre/lib"
if [ -d "$jre_lib/aarch64" ]; then
    jre_lib="$jre_lib/aarch64"
fi
LD_LIBRARY_PATH="$jre_lib/server:$jre_lib:$native" \
    /system/bin/linker64 "$native/libbamboo_glibc_host.so" \
    "$jre" "$native" "$files" "$files/glibc-worker-probe.jar"
```

检查 `BAMBOO_GLIBC_BOOTSTRAP` 与 `glibc-worker.log` 中的 `BAMBOO_GLIBC_START`，核对所选 profile。
`BAMBOO_GLIBC_LZ4_OK` 表示 Linux ARM64 LZ4 JNI 压缩和解压校验成功。

要独立回归普通游戏所用的 worker，可在同一验证包内用 Java 处理器运行无参数探针。它直接使用原始 JAR 解出的库。运行目录应是此次测试专用的应用私有目录。

```sh
LD_LIBRARY_PATH="$native" /system/bin/linker64 "$native/libbamboo_java_processor.so" \
    "$jre" "$native" "$files" "$files/glibc-worker-native.jar:$files/glibc-worker-probe.jar:$files/lz4-java-1.8.0.jar" \
    dev/bamboo/game/GlibcWorkerProbe
```
