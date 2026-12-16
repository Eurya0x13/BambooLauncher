# Android 帧同步

## 限帧交接

游戏持有目标帧率。合作客户端在 `glfwSwapBuffers` 前调用
`bambooGlfwOfferFramePacing(window, target_millihz)`，交换返回后立即读取
`bambooGlfwFrameWasPaced(window)`。请求只对下一次交换有效。回执为真时，
客户端跳过这一帧自己的限帧等待。提交失败由宿主单独处理，Swappy 已承担的等待
仍以交接回执报告。[GLFW 接口](../game/host/glfw_pacing.h) - [Controller](../game/present/controller.c)

Controller 根据原生交换间隔、显示时序和当帧上限选择候选。交换间隔确认为 0 或 1 时，
Controller 始终将屏幕峰值刷新率作为刷新率投票交给 Android，并同步到 `GameActivity` 窗口的
`preferredDisplayModeId` / `preferredRefreshRate`（避免为限帧而降面板刷新率，防止超时惩罚加倍或触发 OEM 异常中间档位）；
解绑 Surface、失焦或时序不可用时清除。选拍使用当前实际刷新率，切档或更换绑定时清除旧相位。

整除时使用固定间隔，120 Hz 下 60 FPS 每两拍上屏一次。其余情况按游戏目标周期
累计选拍误差，在能赶上的合成截止中选择最接近的目标。144 Hz 下 60 FPS 每 12 拍
分配 5 帧，165 Hz 下每 11 拍分配 4 帧。游戏的帧率上限由同一个限帧器执行。
[Android 帧率请求](https://developer.android.com/media/optimize/performance/frame-rate)  - 
[mpv 的误差累计](https://github.com/mpv-player/mpv/blob/master/player/video.c#L841-L849)

## 呈现与回退

Presenter 在 MobileGL 的真实 EGL Display、Draw Surface 和 Context 上复核候选。
默认构建在 120 Hz 单拍交接满足条件时可选 Swappy。多拍和交替拍数走系统 EGL
截止调度。Presenter 只写入呈现时间戳，帧尾限帧器负责安排下一帧。写入前再次检查
Surface 代际、绑定、显示模式版本和时效。写入 EGL 的最早呈现时间最多领先当前时刻两拍。错过目标时，
系统 EGL 按游戏请求的交换间隔提交，下一次验证成功后重新对齐。交替拍数时，
能赶上最近一拍的帧沿用 EGL 的自动时间戳。需要跨过一拍时，EGL 的最早呈现时间
设在目标拍与前一拍之间，给合成器的刷新预测留出余量。
[Presenter](../game/present/presenter.c)  - 
[截止调度](../game/present/frame_schedule.c)

VSync 开启且提交持续快于面板刷新时，系统 EGL 可以按单拍调度（`single_refresh`）。
该路径适用于没有上报上限、不限帧或交接上限高于面板刷新率的情况。连续八个提交间隔
短于七拍半时启用，长于八拍半或单次间隔达到两拍时退出。若两次提交都赶得上同一个
合成截止，第一帧沿用自动时间戳，第二帧才提示下一拍。没有相邻拍、截止已过或上帧
已被推迟时使用自动时间戳。此路径不接管限帧等待，VSync 关闭时保持直接提交。

Swappy 接管要求 Android 12 或以上、后端可用、完整帧可提交，且原生 Surface 支持并接受零交换间隔。
进入系统 EGL 路径时还原游戏的间隔并清理遗留的呈现时间戳，普通提交沿用
MobileGL 的 damage 参数。一个帧最多由一个后端执行最终交换。Swappy 在会话内
随 Surface 绑定与解绑，退出时销毁。系统负责选择显示模式，项目屏蔽 AGDK 自身的
刷新率投票。[Swappy 接入](../game/swappy/presentation.c) - [刷新率投票补丁](../third_party/swappy/host-display-votes.patch)

Agent 按类和方法签名匹配 `RenderSystem` 或 `FramerateLimiter` 的
`public static void limitDisplayFPS(int)`。前者等待时分发 GLFW 事件，后者只使用
单调时钟等待。原生桥未连接时执行原方法。设置 `adb shell setprop debug.bamboo.disable_fps_pacer 1`
并重启游戏进程可切回原版，设为 `0` 后重启恢复，也支持环境变量 `BAMBOO_DISABLE_FPS_PACER`。

帧尾上报的上限用于下一帧选拍和 ADPF 预算，连续两次提交未上报就恢复峰值，但不降低显示刷新率投票。
已在绘制前或 Swappy 等待过，或 EGL 确认间隔为 1 且上限达到有效刷新率时，帧尾跳过等待。
在高刷面板且 Choreographer 给出有效合成截止时，限帧器按同批候选时间戳的间隔推进网格，按选拍误差校正分数拍。
其余情况按固定周期推进截止时间，切档、显示模式变化或迟到一周期时重新起算。
Vulkan 不推断 EGL 的同步状态。[原生限帧器](../game/present/fps_pacer.c)

默认构建在 Android 13 及以上为原版 1.21.4 的 90 FPS、120 Hz、VSync 开启
组合提供绘制前限帧。Controller 使用近期从开画到 GPU 完成的时间估计开画截止，
用已上屏帧的回执校正选拍。Presenter 在 MobileGL 的实际 EGL Surface 上设置
目标拍之前半个刷新周期的呈现时间，随后沿用系统 EGL 的交换和 damage 参数。
回执通过过去帧的 EGL 时间戳查询取得。时间戳暂不可用、切档或换 Surface 时，
游戏限帧可以继续执行。当帧已经在绘制前等过时，保留该帧的交接回执。
[Controller](../game/present/controller.c) - [绘制前调度](../game/present/draw_pacing.c)

## 帧同步回归

主机回归要求 JDK 17、C/C++ 编译器和 Mesa EGL 开发环境，覆盖调度、回退与
解绑顺序，从仓库根目录运行。

```sh
bash scripts/android/check-pacing.sh
```

真机使用支持 Swappy 的 ARM64 Android 12 或以上设备。构建并安装脚本输出的
pacing 探针后，传入设备序列号和对应 APK 路径。测试会将探针送回前台以验证
Surface 换代，同时检查交换回执、VSync 回退和重新交接。

```sh
bash scripts/android/build-probe.sh target/bfp-probe pacing
bash scripts/android/check-pacing.sh "$ANDROID_SERIAL" target/bfp-probe/bamboo-pacing-probe.apk
```

## 采集与复算

EGL 上屏统计在后台读取回执，按提交顺序计入 HUD。常规 HUD 查询在后续第 3 次提交
时开始，尚未返回的时间戳在第 7 次提交时重查。仍待返回时，若 Surface 保留了足够的
历史记录，可在第 8 次提交时再查一次。历史已过期时停止这次额外重试，直到 Surface
换代。统计窗口覆盖完整时使用实际上屏时间间隔，保留跨窗口的漏拍。回执不完整时
用 `≈` 标记估算值，不用屏幕刷新率填补缺失的回执。

使用 `BAMBOO_ANDROID_FRAME_BASELINE` 选择 `system-egl`、`swappy-upstream`
或 `swappy-bamboo` 构建对照 APK。构建将基线与原生库摘要写入
`assets/game/frame-baseline.json`。验证时同时核对实际使用的后端，
根据 `BAMBOO_PRESENT_STATE` 和 Perfetto 的交换调用判断结果。

比较同一设备、游戏版本、存档、视角、分辨率、刷新率、游戏帧率上限和 VSync。
采集要求同一游戏进程、渲染线程和同一代 SurfaceFlinger 游戏图层。
BufferQueue 占用按对应 BLAST 图层归属，消费者事务按该图层的 `BufferTX` 统计。
EGL 呈现时间是提交给合成器的目标。使用实际呈现时间戳计算显示 FPS 和帧间隔，
分别报告游戏循环、入队与显示指标。
复核覆盖范围、时钟窗口、轨迹数据丢失及图层归属后再比较样本。

```sh
python3 scripts/android/android_frame_capture.py target/frame-qa/system-egl-01 \
    --serial "$ANDROID_SERIAL" --scenario test-scene.json \
    --trace-processor /path/to/trace_processor_shell \
    --warmup 25 --seconds 15 --expect-baseline system-egl --expect-backend system-egl

python3 scripts/android/android_frame_report.py \
    --trace-processor /path/to/trace_processor_shell target/frame-qa/system-egl-01
```

场景 JSON 的 `workload` 描述测试负载。采集目录包含 `capture.json`、`rates.json`、
Perfetto 轨迹和 SurfaceFlinger 快照。用 `--json` 保留复算的样本数量和时间窗口，
多渲染线程场景用 `--render-tid` 指定线程。逐帧归因使用 `--frame-timeline`
和匹配的验证构建。回放、交接核验与 GPU 各阶段分析入口见
[Android 工具脚本](../../scripts/android/)。
