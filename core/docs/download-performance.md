# 下载性能验收

Linux x86_64 Release，回环 HTTP，耗时单位为 ms。各行只对照相同负载，公网吞吐另测。

## 多安装调度

[测试负载](../../test/core/download/network_benchmark.rs)为 8 个安装共享延迟 60 ms 的慢源，32 个请求占满后访问健康源。基线 `fd8f1d2`，固定并发上限，交替 50 对。

| 指标 | 中位数（FIFO → 动态分配） | P95（FIFO → 动态分配） |
| --- | ---: | ---: |
| 已有安装最慢的健康请求 | 117.08 → 56.91 | 121.33 → 60.03 |
| 新安装的健康请求 | 117.16 → 56.83 | 121.37 → 59.92 |
| 含慢源的整批请求 | 135.32 → 134.27 | 140.57 → 138.74 |
| 纯健康源，4 个安装共 256 个请求 | 22.30 → 22.70 | 27.26 → 24.32 |

## 文件与安装

| [测试场景](../../test/core/minecraft/download_plan.rs) | 基线 | 中位数（改动前 → 后） |
| --- | --- | ---: |
| 257 个小文件，冷下载并落盘 | `fd8f1d2` | 39.78 → 38.61 |
| 257 个文件，缓存校验 | `fd8f1d2` | 0.501 → 0.480 |
| 慢库 120 ms，处理器 70 ms，必读慢库 | `37e3a15` | 192.09 → 191.94 |
| 同负载，处理器无需慢库 | `37e3a15` | 191.37 → 121.25 |
| 同一安装，健康源排在 48 个慢源文件后的首请求延迟 | `e5cbd01` | 156.16 → 0.013 |

## 复测

每项单独运行。对照版本使用同一测试，核对响应、文件摘要和请求次数。

```sh
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
cargo test --locked --release -p bamboo-core --lib
cargo test --locked --release -p bamboo-core --lib benchmark -- --ignored --nocapture --test-threads=1
```
