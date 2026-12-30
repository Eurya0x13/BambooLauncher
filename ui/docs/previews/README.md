# BambooLauncher 界面档案

**设计系统 1.8 · 2026-12-15**　[组件和页面规范](../DESIGN_SYSTEM.md) · [布局与动效参数](../../assets/design/tokens.toml)

以下截图记录了拍摄时的界面。当前实例详情和设置入口见[设计规范](../DESIGN_SYSTEM.md#独立实例详情)。

## 默认深色主题

桌面端使用纯色背景和 100% 界面缩放。点击页面名称查看原图。

| 语言 | 首页 | 实例概览 | 资源 | 外观 |
| --- | --- | --- | --- | --- |
| 简体中文 | [首页](launcher-home.png) | [实例概览](launcher-overview.png) | [资源](launcher-resources.png) | [外观](launcher-theme.png) |
| English | [Home](launcher-home-en.png) | [Overview](launcher-overview-en.png) | [Discover](launcher-resources-en.png) | [Appearance](launcher-theme-en.png) |

## 1.8 · 设置条目

以下对照来自同一个 1280 × 938 的 Linux 桌面窗口，使用隔离的测试目录。扫描结果和磁盘容量取自测试环境。点击图片可查看原图。

| 页面 | 调整前 | 调整后 |
| --- | --- | --- |
| 游戏目录 | [![原目录布局](settings-directories-before.png)](settings-directories-before.png) | [![目录主行最小高度 56，文件数和容量分列对齐](settings-directories-after.png)](settings-directories-after.png) |
| Java 运行时 | [![原运行时表格](settings-java-before.png)](settings-java-before.png) | [![记录统计移入分组标题，表格共用磁贴边框](settings-java-after.png)](settings-java-after.png) |

验收时点击目录行的上沿和下沿附近，确认两处都能展开和收起。核对「其他启动器数据」与上方容量列的右边缘，末行保留空位。Java 记录的路径与操作按列对齐。

## 1.8 · 皮肤预览

[原头像预览](skin-before.png) · [当前皮肤正反面](skin-after.png) · [待应用皮肤正反面](skin-pending.png)

桌面离线测试账户使用内置细手臂皮肤，改选粗手臂皮肤时仅更新预览。点击取消后，正面、背面和手臂类型都应恢复。微软账户的披风未在这组截图中验证。

## 1.7 · 历史实拍

这些截图取自 Linux 桌面端的 GPUI 实际窗口，使用 X11 软件渲染和 100% 缩放。实例页面使用 300 个测试实例，账户页面使用三个离线测试账户。主页面和标签的对照图截取同一 1280 × 680 窗口中的 640 × 360 区域，展示目标内容首次可见的画面。时长取自实现。前后构建配置不同，图片只用于比较视觉效果。

## 品牌标志

[方块竹林 01 · 浅底](../../assets/desktop/bamboo-light.svg) · [深底](../../assets/desktop/bamboo-dark.svg) · [主页横幅](bamboo-launcher.svg)

常规概览的[浅色窗口](instance-overview-light.png)和[深色窗口](instance-overview-dark-en.png)展示定稿在顶栏的实际尺寸。此前的布局和动效对照图保留拍摄时的旧标志。

## 页面与标签

| 场景 | 调整前 | 1.7 |
| --- | --- | --- |
| 实例 → 设置 | ![设置页原首帧](page-before.png) 从下方 24 px 上移，初始不透明度 55%，220 ms | ![设置页现首帧](page-after.png) 从下方 12 px 上移，初始不透明度 84%，180 ms |
| 游戏管理 → 外观 | ![外观标签原首帧](tabs-before.png) 正文移动 24 px，初始不透明度 60%，220 ms | ![外观标签现首帧](tabs-after.png) 正文移动 12 px，初始不透明度 88%，与下划线同为 160 ms |

缩短距离和提高首帧不透明度，方便切页时直接读标题和字段。快速选中另一标签时，正文立即换成目标内容，保留当前位移。下划线从可见位置转向新目标。启用减少动效后，本次采样中两个场景都从原画面直接切到最终画面。

## 布局与输入

| 实际窗口 | 复查要点 |
| --- | --- |
| [浅色中文 · 1280 × 680](instances-light.png) | 实例标题旁显示匹配数量。置顶、收藏和自定义分组配合文字标记，版本与加载器列保持对齐。 |
| [深色中文 · 1280 × 480](instances-dark-short.png) | 滚动并勾选实例后，表头、筛选、多选操作及已选数量仍可见。 |
| [深色英文 · 1680 × 940](appearance-dark-en.png) | 从游戏管理切到外观时，较长的英文标签保持单行，下划线匹配实际宽度。 |

本轮还检查了从实例详情按 Enter 返回、从添加账户弹窗按 Esc 返回，以及连续切换标签后的停留页面。Android ARM64 通过编译检查，以上图片均为桌面采样。

## 实例详情

| [原概览 · 1280 × 480](instance-overview-before.png) | [修改后概览 · 1280 × 480](instance-overview.png) |
| --- | --- |
| ![原概览只显示部分配置，内容入口在首屏下方](instance-overview-before.png) | ![四行配置、模组和四个内容分类同时可见](instance-overview.png) |

实例图标、标签栏与正文左对齐。右侧「返回实例」为 36 逻辑像素高的直角描边按钮，按键盘 Enter 返回时焦点回到原实例行。点击「世界存档」直达内容管理的对应分类，点击模组摘要进入模组管理。含额外参数或整合包的实例可继续向下滚动。

[常规概览 · 1280 × 800](instance-overview-light.png) 展示启动设置与逐行内容预览。[工具页 · 1280 × 800](instance-tools.png) 左侧列出用途，右侧只展开当前工具。健康检查启动前显示检查范围。在短窗口中，左栏可独立滚至「桌面快捷方式」。[深色英文 · 1680 × 940](instance-overview-dark-en.png) 下六个标签保持单行。修改整理草稿后切到概览再返回，仍显示该草稿。英文返回按钮按内容加宽，两种语言下的按钮高度和右侧留白相同。

## 历史账户列表

以下截图记录旧列表的两次迭代。桌面和 Android 现已共用[角色与衣柜工作区](../DESIGN_SYSTEM.md#账户管理)。

| [原布局 · 1280 × 580](accounts-before.png) | [旧列表 · 1280 × 580](accounts-light.png) |
| --- | --- |
| ![原布局的独立磁贴和右端勾号](accounts-before.png) | ![共用外框，使用中紧跟账户名](accounts-light.png) |

[深色英文宽窗 · 1600 × 840](accounts-dark-en.png) 中每行的账户操作保持右对齐。选择账户时，名称旁的状态和侧栏摘要同时更新。打开另一账户的皮肤、重命名或移除弹窗后按 Esc，当前账户保持不变。

## 独立交互参考

- [外观设置 HTML](appearance.html) 用于体验主题、字体和壁纸组合。当前页面结构以 GPUI 实现和上方截图为准。
- [Android 启动层 HTML](android-startup.html) 用于查看原生启动层的构图。其动画与启动器的 GPUI 页面分开维护。
