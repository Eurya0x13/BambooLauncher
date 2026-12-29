# BambooLauncher

## 前端设计与实拍
新增或修改桌面、Android 页面和共用组件前，必须先读根目录 [DESIGN.md](DESIGN.md)，
使用 [$bamboo-launcher-ui](.agents/skills/bamboo-launcher-ui/SKILL.md)。
先查共用组件与 ui/assets/design/tokens.toml，禁止在页面中随意写间距、圆角、字号或控件尺寸。
完成后运行 `python3 -B scripts/ui/check_design.py`，从受影响平台的真实入口渲染并截图。
逐张检查对齐、留白、层级与移动端适配，发现问题主动修复并按相同步骤复拍，交付截图和结果。
Android 使用授权真机。缺设备时继续其他验收并明确列出真机待验项。

## 代码风格
沿用所在文件的命名和缩进，新增或修改的代码每行不超过 100 列。函数内每条语句单独一行，不同逻辑段之间留一空行。
仅格式化本次改动，保持语义不变。Rust 用 `rustfmt`，Zig 用 `zig fmt`，格式化后复查行宽。

## 交付与验收
按受影响的平台验证实际入口。日常开发、调试、测试和 UI 验证用 fast（继承 Release，保留完整调试信息与增量编译），不用 Debug。性能验收与正式构建用 Release，保留 CARGO_PROFILE_RELEASE_DEBUG=2 和 CARGO_PROFILE_RELEASE_STRIP=none，仅剥离打包副本。

- 首次检出、清空 `target/` 或更新补丁后，直接调用 Cargo 前先运行 `cargo build-platform prepare`。平台构建自动准备依赖。
- 桌面日常构建 `cargo build-platform desktop --profile fast`，测试 `cargo test --profile fast`，产物在 `target/fast/`。
- Android 日常验证 `cargo build-platform android target/android-validation`，性能验收 `cargo build-platform android --profile release target/android-validation`。核对 `target/android-validation/apk/` 中的 APK 和 `target/aarch64-linux-android/<profile>/libbamboo_launcher.so` 原始符号。正式签名发布按 [Android 构建文档](android/docs/README.md) 使用 `--release <版本标签>`。

## 构建边界
检查脚本、参数和环境变量解析后的路径，项目缓存、中间产物和临时验证限于当前工作区根目录的 `target/`，隔离任务用 `target/<任务名>/`。空间不足也不迁到 /home。复用并保护验证目录中的签名密钥、GPUI 检出和依赖缓存。
