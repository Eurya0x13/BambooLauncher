# 下载器

## 待办

- [ ] 代理与元数据。验证冷连接、连接复用、认证和 POST 重试边界。
- [ ] 关键元数据的延迟备用请求。对照首个有效结果、额外流量和请求数，遵守手动选源和 `Retry-After`。
- [ ] 跨安装持久缓存。验证空间回收、摘要冲突、异常退出和原子发布。
- [ ] 跨源分段。验证强校验器、内容一致性与直传回退。

## 已实现

| 模块 | 约束 |
| --- | --- |
| [传输](../src/download/mod.rs) | 共用 Tokio 运行时，支持分段、续传、校验和同内容复用 |
| [选源](../src/minecraft/mirror.rs) | 手动选源优先，自动模式保留重采样 |
| [文件调度](../src/download/scheduler.rs) | 每个安装最多 12 个文件同时执行，按声明来源轮转 |
| [HTTP 调度](../src/download/network.rs) | 进程最多 32 个请求，每个安装每个实际来源最多 8 个。满载时按来源和安装分配，老请求保序 |
| [安装依赖](../src/minecraft/download/graph.rs) | 处理器按需等待输入，全部成功后发布加载器配置 |

[性能验收](download-performance.md) · 参考 [uv](https://github.com/astral-sh/uv/blob/main/crates/uv-installer/src/preparer.rs)、[Chromium](https://github.com/chromium/chromium/blob/main/services/network/resource_scheduler/resource_scheduler.cc)、[aria2](https://github.com/aria2/aria2/blob/master/src/AdaptiveURISelector.cc)
