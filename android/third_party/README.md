<!-- Copyright (c) 2026 eurya0x13 -->

# Android 第三方构建输入

此目录维护 Android 构建消费的上游补丁、许可、预编译二进制和校验值。
Bamboo 的 C/C++ 宿主适配位于 [android/game/](../game/)。

| 目录 | 内容 |
| --- | --- |
| `oshi/`、`filament/` | 硬件适配和渲染探针所需的许可 |
| `glfw/`、`gpui-mobile/` | Android 宿主适配补丁 |
| `glibc-worker/` | GNU JNI 图像许可。随包 GNU 运行时的许可来自同一份 ARM64 SDK |
| `lwjgl/` | ARM64 随包库及许可 |
| `openal/` | OpenAL Soft 1.24.3 的按需录音授权与 Oboe 1.11.2 播放适配 |
| `lwjgl2/` | 兼容 Java 源、生成器补丁与运行时许可 |
| `turnip/` | Android ARM64 预编译 Turnip 驱动的 Mesa 和 Android 适配许可 |
| `zink/` | Mesa 26.3.1 的 Android EGL 平台和 Kopper 窗口补丁 |
| `swappy/` | AGDK Frame Pacing 源树的补丁 |

来源、版本和下载校验由 [scripts/android/](../../scripts/android/) 维护。
更新依赖时，按锁定的上游输入复查补丁，并核对 APK 内的库与许可。
