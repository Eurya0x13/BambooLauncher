# Android 宿主

Android 宿主将共享 Rust 库和 GPUI 界面装配进 APK。Java 源码位于 [java/](java/)，
C/C++ 游戏宿主位于 [game/](game/)，依赖补丁和许可证位于
[third_party/](third_party/)。

开发与验证见 [Android 开发文档](docs/README.md)。在仓库根目录使用
`cargo build-platform android PATH_TO_VALIDATION` 构建 ARM64 验证包。
