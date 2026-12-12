# 下载器

## 待办

- [ ] 跨源分段。验证强校验器、内容一致性与直传回退。

## 已实现

| 模块 | 约束 |
| --- | --- |
| [传输](../src/download/mod.rs) | 共用 Tokio 运行时，支持分段、续传、校验和同内容复用 |
| [持久缓存](../src/download/cache.rs) | 实例独立文件按摘要复用，复制时校验清单中的长度和全部摘要。按文件修改时间从旧到新回收，目标上限 1 GiB、4096 个文件 |
| [选源](../src/minecraft/mirror.rs) | 仅自动模式对游戏版本目录、Forge 和 NeoForge 列表、Fabric 元数据启用备用请求。连续 350 ms 无进展才触发，先通过解析的结果生效。遵守 `Retry-After` |
| [文件调度](../src/download/scheduler.rs) | 每个安装最多 12 个文件同时执行，按声明来源轮转 |
| [HTTP 调度](../src/download/network.rs) | 进程最多 32 个请求，每个安装每个实际来源最多 8 个。满载时按来源和安装分配，老请求保序 |
| [元数据](../src/download/http.rs) | 共用代理连接池，本机预览直连。CurseForge 密钥仅发往 API。只有 Modrinth 版本查询收到 429 后可重试一次 POST |
| [安装依赖](../src/minecraft/download/graph.rs) | 处理器按需等待输入，全部成功后发布加载器配置 |

[性能验收](download-performance.md) · 参考 [uv](https://github.com/astral-sh/uv/blob/main/crates/uv-installer/src/preparer.rs)、[Chromium](https://github.com/chromium/chromium/blob/main/services/network/resource_scheduler/resource_scheduler.cc)、[aria2](https://github.com/aria2/aria2/blob/master/src/AdaptiveURISelector.cc)
