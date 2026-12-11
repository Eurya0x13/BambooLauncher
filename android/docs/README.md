# Android 开发文档

本目录说明 APK 构建、Android 平台接口和游戏呈现的验证方法。

## 源码

- [Java 源码](../java/)按包名组织 Activity、运行时适配、注入代码和构建工具。
  主应用包为 `com.eurya0x13.bamboo.launcher`。
- [Rust 装配入口](../launcher/)连接共享核心库、GPUI UI 和 JNI。
- [游戏宿主](../game/)实现 NativeActivity、JVM、Surface、GLFW 与呈现。
- [第三方输入](../third_party/)维护上游补丁、校验值、随包库和许可。
- [平台脚本](../../scripts/android/)提供构建与回归入口。
  [测试源码](../../test/android/)包含 C、C++、Java 和 Python 用例。

## 构建验证 APK

构建目标为 ARM64，最低 API 为 29。准备 JDK 17、Android SDK Platform 34、
Build Tools 36.0.0、NDK 30.0.16138531、CMake、Ninja 和 Rust 的
`aarch64-linux-android` 目标。可用 `ANDROID_SDK_ROOT` 或 `ANDROID_NDK_HOME`
指定工具链目录。

验证目录提供 `gpui-mobile/` 的 `7548ebc4b24f00494af9976af8852c7163ded9ce`
检出与 `apk/validation.jks`。构建脚本会应用 GPUI 0.3.14 适配和 Android 平台补丁。
从仓库根目录执行以下命令，将 `PATH_TO_VALIDATION` 替换为验证目录。

```sh
cargo build-platform android PATH_TO_VALIDATION
```

普通 APK 会从 `sdk_revision` 锁定的 glibc-worker 源码构建 GNU JNI。Linux 构建机需要 ARM64 GNU C/C++ 交叉工具链、glibc 开发头文件、bison、gawk 和 texinfo。ARM64 的 GNU C++ 运行库还需要 GMP、MPFR 和 MPC 开发包。通过 `BAMBOO_GLIBC_WORKER_SOURCE` 可复用对应提交的源码。第二个参数可指定同一检出，为 APK 另打独立的同线程验证宿主。 [同线程 JNI 验证](game-host-tests.md#glibc-worker-的-lz4-回归)

完整 APK 当前构建 ARM64。验证 x86_64 的 JVM 与 GNU JNI 时，可把 `x86_64` 传给 `scripts/android/prepare-runtimes.sh` 的第二个参数，以及 `scripts/android/glibc-worker/prepare.sh` 的第六个参数。为每种 ABI 使用各自的运行时缓存目录。Java 8 的 JVM 库分别位于 `lib/aarch64` 与 `lib/amd64`，Java 17 起统一位于 `lib`。

Cargo 清单生成到验证目录的 `launcher/`，通过路径依赖编译仓库里的核心库和
界面库。成功时输出签名检查通过的 APK 路径，制品位于验证目录的 `apk/`。

### 随包 PanVK

脚本下载并校验固定的 JMVK 发行包，将预编译的 ARM64 驱动和加载器打包。
游戏通过 SDL3 启动且显式请求 `--graphicsBackend vulkan` 时使用随包驱动。

```sh
bash scripts/android/sdl3/build-vulkan-probe-driver.sh target/android-panvk
BAMBOO_VULKAN_PROBE_DRIVER_DIR="$PWD/target/android-panvk/package" \
    cargo build-platform android PATH_TO_VALIDATION
```

## 回归

窗口、游戏音频和 glibc JNI 探针的构建步骤与通过条件见[游戏宿主验证](game-host-tests.md)。帧同步的主机测试需要 JDK 17、C/C++ 编译器、EGL 开发头文件及 Mesa EGL。

```sh
bash scripts/android/check-pacing.sh
```

真机回归可附加 ADB 序列号和已安装的探针 APK 路径。
具体条件和步骤见 [帧同步回归](frame-pacing.md#帧同步回归)。

## 技术参考

- [游戏宿主](game-host.md)描述进程、JRE、原生库、Surface 和触控。
- [glibc 模组兼容](game-host.md#glibc-模组兼容)说明 Linux ARM64 JNI 库如何装载及其依赖要求。
- [游戏启动进度](startup-progress.md)描述阶段信号、启动动画和游戏画面交接。
- [帧同步](frame-pacing.md)描述当帧交接、呈现回退和采集方法。
- [LWJGL 2 Zig 兼容层](lwjgl2-compat.md)记录原版 1.12.2 的支持范围和分阶段验收。

验证目录的 `apk/` 保存签名材料和制品，`game-qa/` 保存采集证据。
