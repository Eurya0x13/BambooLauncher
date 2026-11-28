# Cosmic Text 0.19.0

BambooLauncher 通过 Cargo 的本地补丁将此版本接入 GPUI。源码来自 [crates.io 的 0.19.0 发行包](https://crates.io/crates/cosmic-text/0.19.0)，对应上游提交 `c24886c2471e5606587c46090cd25dbbf209186b`。目录保留源码与上游双许可证。

- Linux 从 Fontconfig 读取已配置的字体目录索引。字体数据保留为文件引用，由排版时的字体匹配打开。系统索引不可用时沿用上游的目录扫描。字重转换使用 Fontconfig 2.13 提供的 `FcWeightToOpenTypeDouble`。
- 字重匹配先按字体族筛选候选，再读取可变字重的范围。排版引擎按字体面缓存范围及不存在字重轴的结果，字体库可变借用时清理缓存。
