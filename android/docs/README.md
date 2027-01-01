<!-- Copyright (c) 2026 eurya0x13 -->

# Android 开发文档

本目录说明 APK 构建、Android 平台接口和游戏呈现的验证方法。

排查启动失败、闪退或线程调度问题时，参见[采集 Android 诊断包](collect-debug.md)。

## 源码

- [Java 源码](../java/)按包名组织 Activity、运行时适配、注入代码和构建工具。
  主应用包为 `com.eurya0x13.bamboo.launcher`。
- [Rust 装配入口](../launcher/)连接共享核心库、GPUI UI 和 JNI。
- [游戏宿主](../game/)实现 NativeActivity、JVM、Surface、GLFW 与呈现。
- [第三方输入](../third_party/)维护上游补丁、校验值、随包库和许可。
- [平台脚本](../../scripts/android/)提供构建与回归入口。
  [测试源码](../../test/android/)包含 C、C++、Java 和 Python 用例。

## 构建验证 APK

构建目标为 ARM64，最低 API 为 29。以下按 Linux x86_64 主机说明，
[原生库脚本](../../scripts/android/lwjgl3/build-native.sh)直接使用 NDK 的 `linux-x86_64` 工具链。
准备 [Zig 0.16.0](../../scripts/android/ci-install-zig.sh)、JDK 17、Android SDK Platform 34、
Build Tools 36.0.0、NDK 30.0.16138531、CMake、Ninja 和 Rust 的
`aarch64-linux-android` 目标。可用 `ANDROID_SDK_ROOT` 或 `ANDROID_NDK_HOME`
指定工具链目录。

构建脚本先[准备共享依赖补丁](../../docs/README.md#上游依赖补丁)，再解析启动器清单。
验证目录提供 [gpui-mobile 上游](https://github.com/itsbalamurali/gpui-mobile)
的[固定版本](../third_party/gpui-mobile/REVISION)检出与 `apk/validation.jks`。
迁移已有验证目录时，先将旧的 `gpui-mobile/` 整个移到工作区 `target/` 下另存，
保留签名密钥和其余缓存。在仓库根目录准备新检出并离线验证补丁序列。

```sh
export VALIDATION_DIR="$PWD/target/android-validation"
git clone --no-checkout https://github.com/itsbalamurali/gpui-mobile.git \
  "$VALIDATION_DIR/gpui-mobile"
revision=$(cat android/third_party/gpui-mobile/REVISION)
git -C "$VALIDATION_DIR/gpui-mobile" checkout --detach "$revision"
python3 -B -m unittest discover -s test/build-platform -p test_mobile_patches.py
```

上游直接依赖官方 GPUI 0.3.0。更新版本时同步检查 Android 启动器锁文件、Java 辅助类和
[构建脚本](../../scripts/android/build-validation.sh)中的补丁顺序。构建按顺序接入首帧回调、
文件与目录选择、系统返回、触摸采样、输入法和游戏内透明 Host。补丁测试会从各个中间状态重放到发布树，
并检查发布构建能拒绝额外改动。真机回归见[触摸检查](touch-validation.md)。
验收步骤见[横屏软键盘编辑](../../ui/docs/DESIGN_SYSTEM.md#横屏软键盘编辑)。

首次建立验证目录时，按 [CI 的验证签名步骤](../../.github/workflows/build-test.yml)准备本地测试密钥。
已有 `apk/validation.jks` 时沿用原文件。以下命令使用上文的 `VALIDATION_DIR`，只适用于验证包。

```sh
: "${VALIDATION_DIR:?请先设置验证目录}"
mkdir -p "$VALIDATION_DIR/apk"
if [ ! -e "$VALIDATION_DIR/apk/validation.jks" ]; then
  keytool -genkeypair -keystore "$VALIDATION_DIR/apk/validation.jks" -storepass android \
    -keypass android -alias bamboo-validation -keyalg RSA -keysize 2048 -validity 30 \
    -dname "CN=BambooLauncher CI"
fi
cargo build-platform android "$VALIDATION_DIR"
```

默认制品为验证目录下的 `apk/BambooLauncher-android-arm64-validation.apk`。
下文的 `PATH_TO_VALIDATION` 均替换为该验证目录。

迭代启动器界面时，可以[安装一次开发壳](#免打包调试启动器)，此后只同步 Rust 库或设计令牌。

日常调试默认使用 `fast`。首次构建会生成独立缓存，之后可复用同一验证目录。Android 启动器 Rust 库继承 Release，使用一级优化、16 个代码生成单元和增量编译，关闭 LTO。游戏运行时与原生驱动的构建选项保持不变。

性能验收使用 `cargo build-platform android --profile release PATH_TO_VALIDATION`。帧基线、帧时间线、性能调优探针及正式签名发布自动使用 Release。两种配置共用验证 APK 文件名，做对比时请先保留前一个 APK。未剥离的库位于 `target/aarch64-linux-android/<配置>/libbamboo_launcher.so`，打包只剥离副本。Android `fast` 将启动器、Core 和 UI 的完整调试信息分离到构建目录下的 `.dwo` 文件中，调试时请保留这些文件。第三方依赖保留文件名和行号，局部变量调试信息不完整。Release 的符号仍在原始库中。内存紧张时可设置 `CARGO_BUILD_JOBS=1` 降低 Rust 构建并发。

设置 `BAMBOO_BUILD_TIMING=1` 可在 `target/build-perf/` 查看阶段耗时和 Cargo 报告。并行阶段的时间有重叠。`fast` 的组件缓存放在验证目录的 `fast-cache/` 下。可用 `BAMBOO_ANDROID_BUILD_JOBS` 覆盖单条原生构建分支的并发数。

Android 游戏仅支持 ARM64。生产包和 [LZ4 探针](game-host-tests.md#glibc-worker-的-lz4-回归) 默认下载 [固定版本](../../scripts/android/runtime-releases.sha256) 的预编译包。构建时先校验缓存，命中后可离线复用。更换版本时，按行成对设置环境变量或 GitHub 仓库变量。

| 发布包 | 版本标签 | SHA-256 |
| --- | --- | --- |
| BambooJDK 8、17、21、25 | `BAMBOO_JDK_RELEASE` | `BAMBOO_JDK_SUMS_SHA256` 校验发布清单 `SHA256SUMS` |
| glibc-worker | `BAMBOO_GLIBC_WORKER_RELEASE` | `BAMBOO_GLIBC_WORKER_SHA256` 校验 `glibc-worker-android-arm64-v8a.tar.gz`，只解包 `borrowed/` |

MobileGL 使用 BambooMGL 的 ARM64 预编译库。清单的 `BambooMGL` 行依次填写版本、
正式包 SHA-256 和可选的同版本诊断包 SHA-256。默认使用
`BambooMGL-android-arm64-v8a.tar.gz`。开启 `BAMBOO_ANDROID_FRAME_TIMELINE=1` 时
使用 `BambooMGL-android-arm64-v8a-diagnostics.tar.gz`，缺少诊断摘要时停止构建。

验证尚未发布的包时，同时指定 `BAMBOO_MGL_ARCHIVE` 和 `BAMBOO_MGL_SHA256`。
构建会验证归档摘要、包内校验表和所选模式的导出接口。正式签名发布禁止本地覆盖。
主机测试从[固定源码](../../scripts/android/mobilegl/revision.sh)读取头文件。

开发时可显式指定本地 JRE 和 JNI SDK，优先于发布包。

- `BAMBOO_JDK_MULTI` 指向包含四份 JRE 归档、对应 `.guest.json` 和 `SHA256SUMS` 的目录。分版本构建时，路径里的 `{major}` 会替换为 Java 主版本。
- `BAMBOO_ANDROID_JNI_SDK` 指向解包的 `borrowed/` 目录。指定 `BAMBOO_GLIBC_WORKER_SOURCE` 或向探针传入源码目录时，读取该目录下已有的 `android-jni/build/arm64-v8a/borrowed/`。缺少 SDK 会报错，构建脚本不会编译 glibc。

Cargo 清单生成到验证目录的 `launcher/`，通过路径依赖编译仓库里的核心库和
界面库。构建同步 [Android 依赖锁](../launcher/Cargo.lock)，并以 `--locked` 编译。
依赖变更时，在验证目录的 `launcher/` 下运行 `cargo metadata --format-version 1`，
审查生成的 `Cargo.lock`，更新仓库的 `android/launcher/Cargo.lock` 后重新构建。
成功时输出签名检查通过的 APK 路径，制品位于验证目录的 `apk/`。

### 免打包调试启动器

在 Linux 上准备上文的工具链、Python 3.11+、`readelf`、ADB 和已授权的 ARM64 测试机。
把验证目录放在 `target/android-validation/`。首次安装会用同一包名和验证签名覆盖验证版，
保留应用数据。若设备已装其他签名的包，安装会失败，脚本不会卸载应用。
先结束游戏、联机房间和前台下载。

```sh
export ANDROID_SERIAL='设备序列号或地址和端口'
python3 -B scripts/android/dev_shell.py install
```

| 变更 | 日常命令 | 生效方式 |
| --- | --- | --- |
| Rust 页面、组件、业务逻辑或嵌入 Rust 的资源 | `python3 -B scripts/android/dev_shell.py update` | 增量编译并同步启动器库，重启启动器 |
| 已接入预览的设计令牌 | `python3 -B scripts/android/dev_shell.py tokens ui/assets/design/tokens.toml --watch` | 保存后自动同步，无需编译或重启 |
| Java、Manifest、Android 资源、引导器、其他原生库或随包资产 | `python3 -B scripts/android/dev_shell.py install` | 重建并覆盖安装开发壳，清除预览覆盖 |

令牌也可使用单独的 TOML 文件，只写需要覆盖的值。去掉 `--watch` 只发送一次。
预览支持 `theme.light` 和 `theme.dark` 的调色板角色、共用圆角 `control/panel/floating/chip/sm`、
标准按钮用到的 `space.s1` 至 `s3`，以及经 `TextStyle` 应用的字号、行高和字重。
布局断点和直接读取编译期常量的代码仍需运行 `update`。
预览文件里有过期字段、非法值或需要编译的改动时，启动器保留上一次生效的样式，
并在 `BambooLauncher` 日志中指出原因。修改 `layout.compact` 等布局项后先运行 `update`。

```toml
[theme.light]
accent = "#5A42AC"

[radius]
control = 4
```

应用在后台读取私有的 `files/bamboo-dev/tokens.toml`，连续两次读到相同内容后生效。
无效值会保留当前进程上次生效的样式。可用 `adb logcat -s BambooLauncher:I BambooDev:I`
查看结果。停止监听后，`reset-tokens` 只清除令牌覆盖，`reset` 同时恢复包内库并重启。

```sh
python3 -B scripts/android/dev_shell.py reset-tokens
python3 -B scripts/android/dev_shell.py reset
```

只需本机构建时运行下列命令。开发壳输出到
`apk/BambooLauncher-android-arm64-dev-shell.apk`，单独的库输出到
`dev-shell/libbamboo_launcher.so`，均相对于验证目录。随后可给 `install` 或 `update`
加 `--no-build` 部署已有产物。保留装到手机上的开发 APK，部署时会与设备上的包对比摘要。

```sh
cargo build-platform android --dev-shell target/android-validation
cargo build-platform android --launcher-only target/android-validation
```

开发壳只用于本地 `fast` 调试。同步通过 `run-as` 在应用私有目录原子替换只读库与摘要，
启动时核验 SHA-256。校验或加载失败会回到包内库，若启动后 3 秒内进程中断，
下次启动也会回到包内库，重新运行 `update` 可重试。部署命令会检查新进程实际加载的摘要。
普通验证包、性能探针和正式包均不包含该加载器。

桌面端可设置 `BAMBOO_DEV_TOKENS` 为 TOML 的绝对路径，运行
`cargo run --profile fast -p bamboo-launcher --features dev-shell` 预览同一份文件。

### Android 自分发更新

正式包仅接受固定基线及仓库补丁组成的 GPUI 检出。构建前清除本地运行时覆盖
`BAMBOO_JDK_MULTI`、`BAMBOO_ANDROID_JNI_SDK` 和 `BAMBOO_GLIBC_WORKER_SOURCE`。
正式包使用独立签名。设置 `BAMBOO_ANDROID_KEYSTORE`、`BAMBOO_ANDROID_KEY_ALIAS`、
`BAMBOO_ANDROID_STORE_PASSWORD`、`BAMBOO_ANDROID_KEY_PASSWORD`，在同一构建目录运行
`bash scripts/android/build-validation.sh --release vX.Y.Z PATH_TO_VALIDATION`。
标签须与 Core 和 UI 的稳定版本一致。将 `apk/BambooLauncher-vX.Y.Z-android-arm64.apk`
按原名附到 GitHub Release，后续版本沿用同一签名证书。

正式版在设置中下载并校验更新，点击安装后交给系统确认。拒绝授权或取消安装可重试。
QA 包仅查看发行版，不能跨签名覆盖。卸载会删除应用专属数据，切换签名之前请先导出实例。

### 随包 Vulkan 驱动

ARM64 启动器同时提供 Adreno 的 Mesa Turnip 和 Mali 的 Mesa PanVK。「设置 → 游戏管理 → 图形设置」里可选择图形 API、OpenGL 渲染器和 Vulkan 驱动。
图形 API 的「自动」跟随游戏默认值，原版 26.4 起优先 Vulkan，之前优先 OpenGL。
已有的显式设置保持不变。原版 26.3 可手动选「原生 Vulkan 优先」。
Vulkan 驱动菜单按 GPU 显示对应的 Mesa 选项。原生 Vulkan 与 Zink 共用这一设置，实例也可以跟随全局。

- **自动选择** 先检查系统驱动，缺少游戏所需的 Vulkan 版本、扩展、特性或队列时再尝试对应的 Mesa 驱动。
- **系统 Vulkan** 只使用系统驱动。
- **Turnip** 或 **PanVK** 直接选择对应的随包驱动，并核对厂商、驱动 ID 和游戏要求。设置按 Mesa 偏好保存，换设备时重新匹配 GPU。

原生 Vulkan 入口限原版 SDL3 客户端。原生 Vulkan 不可用时，游戏走所选的 OpenGL 渲染器。
OpenGL 默认使用 MobileGL。选用 Zink 时，游戏仍使用 OpenGL，Mesa 将绘制命令转换为 Vulkan。
Zink 在游戏进程用离屏上下文检查驱动，不依赖游戏原生 Vulkan 的扩展清单。所有候选失败时回退到 MobileGL。
启动日志记录探测结果和所选驱动。以下命令供单驱动验证包和独立探针使用。

**Adreno / KGSL** 使用 [nihui 发布的 Mesa Turnip 26.3.1](https://github.com/nihui/mesa-turnip-android-driver/releases/tag/26.3.1)。
[驱动配置](../../scripts/android/sdl3/vulkan-driver.sh)固定下载地址和 ZIP 的 SHA-256。
构建脚本将 `libvulkan_freedreno.so` 提取为 `libvulkan_turnip.so`，沿用启动器的加载器，
仅对打包副本剥离符号。
包内的 `assets/licenses/vulkan/TURNIP-NOTICE` 记录许可、发行包地址和校验值。

独立准备 Turnip 仅构建加载器和共享的 adrenotools 组件。完整 APK 仍从
[Mesa 26.3.1 源码](https://docs.mesa3d.org/relnotes/26.3.1.html)构建带 Android WSI 补丁的 Zink，
需要 Meson 1.5+、Ninja、Bison、Flex、glslangValidator 12.2+ 及 Python 的 Mako、
PyYAML、packaging 和 ply。

```sh
bash scripts/android/sdl3/build-vulkan-probe-driver.sh target/android-turnip turnip
BAMBOO_VULKAN_PROBE_DRIVER_DIR="$PWD/target/android-turnip/package-turnip" \
    cargo build-platform android PATH_TO_VALIDATION
```

**本地验证预编译 Zink** 可使用
[LXK-98 的 ARM64 Kopper 归档](https://github.com/LXK-98/zalith-voxy/releases/tag/prebuilt-libs)。
将 `kopper-zink-arm64-v8a.tar.gz` 放在 `target/` 下，执行

```sh
BAMBOO_KOPPER_ARCHIVE="$PWD/target/kopper-zink-arm64-v8a.tar.gz" \
    cargo build-platform android target/android-validation
```

[准备脚本](../../scripts/android/sdl3/prepare-kopper.sh)校验固定摘要，保留配套 EGL 和 Gallium，
只编译应用侧适配库。验证包以 `-kopper.apk` 结尾。取消该环境变量即可恢复源码构建。
此归档的依赖许可清单尚不完整，正式签名和开发壳均拒绝该选项。

该路径要求 Android 11 以上、GLFW 和满足游戏上下文要求的 Vulkan 驱动。
[适配器](../third_party/zink/kopper/)通过 `VULKAN_PTR` 接入所选加载器，仍由 Vulkan WSI
直接提交窗口。此版本的 Kopper 无法安全绑定 pbuffer，SDL3 隐藏窗口按原有策略回退到 MobileGL。
首次 Vulkan 实例创建失败可能导致该第三方库卡住，验证时应保留独立的游戏进程。

**Mali / PanVK** 使用固定版本的 JMVK 预编译包。

```sh
bash scripts/android/sdl3/build-vulkan-probe-driver.sh target/android-panvk panvk
BAMBOO_VULKAN_PROBE_DRIVER_DIR="$PWD/target/android-panvk/package" \
    cargo build-platform android PATH_TO_VALIDATION
```

独立验证时将同一驱动目录传给 SDL3 探针。省略 `BAMBOO_VULKAN_PROBE_TEST_FEATURES`
可单测交换链。功能探针会核对驱动 ID，执行动态渲染、推送描述符、实例除数和多次间接绘制。
检查 Logcat 的 `BambooVulkanProbe`，切后台再返回后应出现新一代 Surface，四个三角形应换色。

```sh
BAMBOO_VULKAN_PROBE_DRIVER_DIR="$PWD/target/android-turnip/package-turnip" \
    BAMBOO_VULKAN_PROBE_TEST_FEATURES=1 \
    bash scripts/android/build-probe.sh target/android-turnip/probe sdl3-vulkan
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
