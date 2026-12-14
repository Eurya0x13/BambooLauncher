# BambooLauncher 工作区约定

## 构建缓存

- 本仓库的桌面端和 Android 构建、测试、检查及临时验证都必须将项目构建缓存和中间产物放在当前工作区根目录的 `target/` 下。禁止在 `/home` 下创建或使用项目构建目录，包括 `~/.cache/` 下的临时目录。
- 优先使用仓库默认构建目录。需要隔离构建时，使用 `target/<任务名>/`。
- 构建前检查环境变量、命令行参数和脚本指定的实际输出路径。若路径指向工作区外，先为本次构建改回工作区内的路径。磁盘空间不足时不要自动改用 `/home`。

## 构建模式

- 桌面端和 Android 的日常开发、调试、测试与界面验证默认使用继承 Release 的 `fast`，禁止 Debug 构建。保留完整调试信息，开启增量编译。不要将 `--profile fast` 和 `--release` 同时使用。
- 桌面端在仓库根目录运行 `cargo build --profile fast -p bamboo-launcher` 和 `cargo test --profile fast`。产物位于 `target/fast/`。
- Android 日常验证运行 `cargo build-platform android target/android-validation`，默认使用 `fast`。复用验证目录中的 GPUI 检出、签名密钥和依赖缓存。未剥离的启动器库位于 `target/aarch64-linux-android/fast/libbamboo_launcher.so`，验证 APK 位于 `target/android-validation/apk/`。
- 正式构建和性能验收使用 Release，保留 `CARGO_PROFILE_RELEASE_DEBUG=2` 和 `CARGO_PROFILE_RELEASE_STRIP=none`。Android 性能验收运行 `cargo build-platform android --profile release target/android-validation`，正式签名发布按 [Android 构建文档](android/docs/README.md) 使用 `--release <版本标签>`。打包时仅剥离副本，保留工作区内的原始符号。
