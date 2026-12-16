# 采集 Android 诊断包

电脑需安装 Python 3.8+ 和 Android SDK Platform-Tools。手机开启 USB 或无线调试并授权电脑。以下命令从仓库根目录运行，Windows 可将 `python3` 换成 `py -3`。[采集脚本](../../scripts/android/collect-debug.py)只依赖 Python 标准库。

先运行 `adb devices -l`，确认目标设备状态为 `device`。无线调试已配对时，可用 `adb connect IP:端口` 连接。多台设备在线时，在采集命令末尾加 `-s 设备序列号`，使用设备列表第一列的值。

## 游戏运行中卡顿或显示异常

留在能复现问题的画面，运行以下命令，直到终端打印 ZIP 路径。

```sh
python3 scripts/android/collect-debug.py -o target/bamboo-snapshot.zip
```

默认在两次游戏线程采样之间等待 2 秒。用 `--interval 5` 延长间隔，或用 `--interval 0` 只取一次快照。分析 `threads-game.txt` 时以各线程的 `WINDOW_S` 为准。`RUN_MS` 是运行时间，`WAIT_MS` 是就绪后等待 CPU 的时间。`skipped` 统计无法可靠计算增量的样本。

## 启动失败、闪退或日志容易被覆盖

先在电脑上启动监听，看到提示后再在手机上启动游戏。复现问题后回到终端按回车，脚本会停止监听并采集快照。监听保留设备已有的 logcat 缓冲。

```sh
python3 scripts/android/collect-debug.py --watch -o target/bamboo-startup.zip
```

需要崩溃堆栈、游戏日志或按进程筛选的 logcat 时，在启动监听前加上 `--include-private-logs`。这会扩大采集范围，可能包含聊天、联机地址和其他实例的日志。

## 查看和分享

先打开 `SUMMARY.txt` 核对设备、游戏 PID 和文件列表。若游戏已经退出，线程快照可能缺失，优先查看 `logcat-live.txt`。核对渲染器时查看 `game-logs/runtime-env.txt` 中的 PID、时间和加载库，避免误用上次启动的文件。使用 MobileGL 时还可查看 `game-logs/mobilegl.log`。

默认只从应用外部目录拉取上述两个诊断文件。加 `--no-logs` 可跳过文件拉取，仍会采集 logcat。脚本会遮盖常见凭据，分享前请检查摘要和日志，删除残留的个人信息。重复采集时更换 `-o` 文件名，避免覆盖前一次结果。

使用 `--adb 路径` 指定 adb 可执行文件，使用 `-p 包名` 选择其他安装包。完整参数见 `python3 scripts/android/collect-debug.py --help`。
