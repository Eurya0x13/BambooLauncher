---
name: bamboo-launcher-ui
description: Design, implement or review BambooLauncher desktop and Android UI with Rust and GPUI. Use before editing launcher pages, shared widgets, typography, spacing, layout, themes or motion. Validate tokens and inspect real screenshots for alignment, hierarchy, whitespace and mobile fit.
---

# BambooLauncher 界面设计与验收

## 改动前

1. 先完整读取仓库根目录 [DESIGN.md](../../../DESIGN.md)。从实际入口复现需求，记下窗口
   与安全区、缩放、语言、主题、数据量、目标动作。改现有页面先截基线。仅讨论或只读评审时
   保持只读，明确区分已有截图和本次实拍。
2. 以 [AppShell](../../../ui/src/desktop/app_shell.rs) 跟到真正渲染的页面。
   从 [桌面](../../../ui/src/main.rs) 和 [Android](../../../ui/src/android.rs) 两端追同一路由。
   检查短窗、场景和降级路径，不能只看同名入口。按下表读取
   [组件与流程文档](../../../ui/docs/DESIGN_SYSTEM.md) 的对应章节。
3. 先复用 [组件](../../../crates/design/src/design_system/)、
   [页面容器](../../../crates/design/src/page_scaffold.rs) 和
   [令牌](../../../ui/assets/design/tokens.toml)。把差异放在可用空间、输入方式和平台能力上。
   统一筛选、排序、列表、菜单、滚动、焦点、确认和任务状态。不要复制桌面控件到手机分支。

| 任务 | 核对路径与容易遗漏的状态 |
| --- | --- |
| 壳层、导航、首页 | 文档第 4、5、6 节。检查安全区、品牌、返回路径与 3D 命中，实拍最近游玩 0 至 5 项，确认占位不响应交互、右侧按钮不遮岛。 |
| [实例列表](../../../ui/docs/DESIGN_SYSTEM.md#实例列表) | 用空列表、单行、满页和大数字核对首卡位置、卡片间距、分页及长按多选。比较短菜单和可滚动菜单的行高、末端对勾、拖动和点外侧收起。 |
| [安装与下载](../../../ui/docs/DESIGN_SYSTEM.md#安装与下载进度) | 用隔离任务检查暂停、继续、失败、重试、多任务切换和窄屏滚动。只有进度可计算时显示比例，速度和估时不可跨阶段沿用。 |
| [Android 输入](../../../ui/docs/DESIGN_SYSTEM.md#横屏软键盘编辑) | 真机检查原地组词、候选、选区、删除和键盘遮挡。按一次返回只收键盘，再点同一输入框可重开。密码字段使用测试占位值。 |
| [实例详情](../../../ui/docs/DESIGN_SYSTEM.md#独立实例详情) | 实例卡短按、长按、拖动取消、更多按钮。详情核对设置、工具、日志和五类内容，打开子页后再返回。 |
| [资源](../../../ui/docs/DESIGN_SYSTEM.md#资源工具栏) | 共用分类、搜索、过滤、目标、版本和分页。验证短窗、空结果、无内容、加载失败、嵌套滚动和重置。 |
| [三步向导](../../../ui/docs/DESIGN_SYSTEM.md#三步新建实例) | 从版本到加载器再到预览，检查返回、长名称、重复选择和异步占位。 |
| [启动](../../../ui/docs/DESIGN_SYSTEM.md#游戏启动) | 两端共用的启动阶段与 Android 游戏进程交接分别验收。 |
| [设置](../../../ui/docs/DESIGN_SYSTEM.md#设置页)、账户 | 主题与壁纸、开关、弹层、账号类型、输入法遮挡、取消与焦点恢复。保护个人数据。 |

## 实现

- 从现有令牌选择同语义的角色。固定间距、字号、圆角和尺寸使用具名令牌。
  若确实缺少角色，修改 TOML、[生成器](../../../crates/design/build.rs) 和对应测试，
  从实现中删去旧值。新组件同时验证浅色、深色、禁用、聚焦、悬停、按下、选中与加载。
- 使用稳定业务 ID、可本地化的名称和可见焦点。操作可用性从真实状态推导。
  触摸端必须能发现指针悬停才能看到的操作。装饰层不拦手势，弹窗打开时阻断底层输入。
- 同一控件的测量、绘制、点击和动画共享槽位。按有效内宽、可见高度和文本实际宽度布局。
  窄屏先重排、再折叠次要项。长英文、中文、三位数、零项和慢加载都不能挤掉关键动作。

## 实际渲染与修正

从仓库根运行下列命令。构建按受影响平台选择，修改共用组件或令牌时两端都要覆盖。

```sh
python3 -B scripts/ui/check_design.py
python3 -B -m unittest discover -s scripts/ui -p 'test_*.py'
cargo build --profile fast -p bamboo-launcher
cargo test --profile fast -p bamboo-design -p bamboo-launcher --lib
cargo build-platform android target/android-validation
```

1. 在独立测试目录运行 `target/fast/bamboo-launcher`，从正常路由进入目标页。Linux 将测试
   进程的 HOME、XDG 数据、配置和缓存放在工作区的 `target/ui-review/` 内，保留显示连接。
   通过窗口截图工具只拍应用。可用 X11 虚拟显示运行同一桌面二进制，安装 xprop 和 FFmpeg 后用
   `python3 -B scripts/ui/capture.py --window "$XID" --name instance-light` 拍指定窗口。
   XID 取自测试窗口，例如 `xwininfo` 的 Window id。不要用 HTML 样稿替代。
2. 按 [Android 技能](../bamboo-launcher-android/SKILL.md) 核对验证包、签名和授权真机。
   只在启动器位于前台且用户交出操作时输入。沿相同路径截图，保留真实安全区。
   使用 `python3 -B scripts/ui/capture.py --serial "$SERIAL" --name detail-tools`
   保存到工作区。无法用真机时列明阻塞，继续桌面短窗和布局测试，不能将它们算作真机结果。
3. 检查桌面 1440×900、1280×480，手机横屏约 800×360 以及受影响断点两侧。
   对共享样式增加中英文、放大、深浅色和壁纸。逐张打开原图，按以下问题定位偏差。
   - 同行上下边线、文字基线、数字列、首尾边距、分隔线和选中背景是否对齐？
   - 间距能否区分组内与组间？空列表有无无效搜索？局部滚动后有无遮挡或意外留白？
   - 主任务是否一眼能找？颜色相近时能否识别状态？长标签和错误提示是否完整可读？
   - 点击与滑动是否落在正确控件？尝试短按、长按、松开、拖动、键盘与系统返回。
4. 对可测量的重复控件记录边界与间距，给计算补测试。动效检查开始、中间和结束帧。
   性能回归按 [性能技能](../bamboo-launcher-ui-performance/SKILL.md) 在同条件下复测。
5. 发现问题先回到共享布局和组件，修复后重新构建、同条件复拍并比较。检查通过后附上
   截图路径、构建版本、设备、操作结果和未验项。静态检查、测试用例与实拍各自报告。
