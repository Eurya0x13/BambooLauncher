# BambooLauncher 工作区约定

## 构建缓存

- 本仓库的桌面端和 Android 构建、测试、检查及临时验证都必须将项目构建缓存和中间产物放在当前工作区根目录的 `target/` 下。禁止在 `/home` 下创建或使用项目构建目录，包括 `~/.cache/` 下的临时目录。
- 优先使用仓库默认构建目录。需要隔离构建时，使用 `target/<任务名>/`。
- 构建前检查环境变量、命令行参数和脚本指定的实际输出路径。若路径指向工作区外，先为本次构建改回工作区内的路径。磁盘空间不足时不要自动改用 `/home`。

## 构建模式

- 禁止使用 Debug 构建。桌面端日常开发、测试和界面验证默认使用继承 Release 的 `fast` 配置，保留完整调试信息。产物位于 `target/fast/`。
- 在仓库根目录运行 `cargo build --profile fast -p bamboo-launcher`。测试使用 `cargo test --profile fast`。不要将 `--profile fast` 和 `--release` 同时使用。
- 正式构建、性能验收和 Android 构建仍使用 `--release`，设置 `CARGO_PROFILE_RELEASE_DEBUG=2` 和 `CARGO_PROFILE_RELEASE_STRIP=none`。打包时若需剥离符号，先在工作区 `target/` 内保留对应的未剥离产物。
