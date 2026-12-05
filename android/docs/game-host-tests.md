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

## 同进程关闭与再次打开 GameActivity

```sh
bash scripts/android/build-probe.sh target/embedded-session embedded-session
bash scripts/android/test-embedded-session.sh target/embedded-session \
    "$BAMBOO_JDK17_ARM64" "$ANDROID_SERIAL"
```

`BAMBOO_JDK17_ARM64` 指向已解包的 BambooJDK 17 ARM64 制品。脚本核对 JRE 的
`libjvm.so` 和 `modules`，并确认手机上安装的测试 APK 与本地散列一致。它用独立
包名打开真实的 `GameActivity` 两次。每轮从 JNI 获取并释放不同代的 Android 窗口，
启动并 join 一条 Java 线程，核对文件读写，再由 ART 销毁 Activity。第二轮必须复用
同一个 HotSpot 和 Android PID。日志和 JSON 留在 `target/embedded-session/run.*`，
设备上的测试包随运行结束卸载。

此变体覆盖可协作返回的 Java 入口和可选的 HotSpot 复用。正式游戏由 `:game` 里的
`GameActivity` 承载，直连路径在该进程内接入 ART、HotSpot 和 Guest。主界面继续使用
Activity 启动和返回结果，游戏结束后可以销毁游戏进程，下一次启动重新创建运行时。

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

提供检出到 `sdk_revision` 的 glibc-worker 源码，构建同线程 JNI 宿主随验证包安装。
两套宿主共用一个 SDK 提交和同一组 JRE 指纹。记录见 [JVM 制品锁](../game/glibc-worker/jvm-profile.toml)。

```sh
cargo build-platform android PATH_TO_VALIDATION PATH_TO_GLIBC_WORKER
```

该宿主以应用 UID 由 `linker64` 启动，在装载 JVM 前初始化信号路由，并在同一线程
执行 JNI 验证。随包 ARM64 Java 8、17、21、25 各有一份 profile。宿主按实际启动的 Java
版本选择，SDK 在安装 JNI 适配器前核对 `libjava.so` 和 `libjvm.so` 的 SHA-256。
解包要验证的随包 JRE，并将 APK 中 `assets/tests/glibc/` 下的三个 JAR
放进同一个应用私有测试目录。测试从原始 LZ4 JAR 读取 Java 类和 ARM64 库。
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

要核对普通游戏所用的借用线程包，可在同一验证包内用 Java 处理器运行无参数探针。
这条命令使用 `assets/game/glibc-worker-native.jar`，将它解到单独的应用私有目录
`game_probe`。原始 JAR 解出的库通过 SHA-256 映射到随 APK 安装的 ELF。这个命令验证
打包和装载，ART 与 HotSpot 的共存需要通过 GameActivity 验证。

```sh
LD_LIBRARY_PATH="$native" /system/bin/linker64 "$native/libbamboo_java_processor.so" \
    "$jre" "$native" "$game_probe" "$game_probe/glibc-worker-native.jar:$files/glibc-worker-probe.jar:$files/lz4-java-1.8.0.jar" \
    dev/bamboo/game/GlibcWorkerProbe
```
