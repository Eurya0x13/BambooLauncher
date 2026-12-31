# Android 触摸回归

使用授权的手势导航设备和 fast 验证包。先核对包名与签名，保留安装数据。
手势过程中保持启动器前台。不要用返回键代替系统边缘手势，也不要用桌面帧率推断触屏体验。

## 构建和检查

在仓库根目录执行以下命令。最后一项需要 Android 构建留下的 gpui-mobile 检出，
缺失时会跳过。它在 target 内离线重放实际补丁序列，检查增量构建和发布树一致性，
并验证有本地修改时发布检查会拒绝继续且保留修改。

```sh
cargo build-platform prepare
python3 -B scripts/ui/check_design.py
cargo test --profile fast -p bamboo-design -p bamboo-ui-widgets -p bamboo-launcher
cargo build-platform desktop --profile fast
cargo build-platform android target/android-validation
python3 -B -m unittest discover -s test/build-platform
```

## 操作与判据

1. 首页按住设置，按下即反馈。先拖出热区松手，留在首页。再在原位轻点，进入设置。
   以按下时进入反馈状态为准，屏幕呈现还需要一次绘制。
2. 在设置的可滚动行起滑，沿纵向越过系统 slop，观察控件不触发。轻点同一行只响应一次。
   长按默认 Java，滑过其它版本后返回原值松手。悬停项应跟手，松手前勾选保持不变。
3. 在长列表中段快速上甩，在移动中的可点击行按停抬手，行不能打开。
   重复甩滑，在按停后不抬手直接反向拖动。再检查撞边回弹可被新按下打断。
4. 从设置开关和灵敏度滑条上轻微斜向竖滑，列表滚动且控件值不变。
   水平拖动时控件接管，列表保持原位。使用测试配置，完成后恢复原值。
   检查启用系统触感时的反馈和关闭后的静默。日志不能证明主观振感。
5. 在 Android 14 以上的设置页从左右边缘慢滑，检查中间帧、滑回取消和提交。
   对资源筛选抽屉重复操作，提交只关闭最上层。使用按键返回和低版本设备验证无预览路径。
   检查切后台、失焦和菜单替换期间旧手势不会关闭新页面。

记录机型、API、导航模式、应用版本、启动日志中的 ViewConfiguration 和各步骤状态。
预测采样取决于系统对当前设备和输入源的支持。没有预测点时使用实际采样。
越界实现沿用 GPUI 的裁切和位移，使用 EdgeEffect 的阻尼和速度交接，
没有调用 Android RenderNode 做非线性像素拉伸。
