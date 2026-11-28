# Minecraft 共享渲染优化

Core 在游戏 JVM 中按原版类结构安装渲染补丁。下表记录通过结构检查的原版正式版，
具体启用条件还包括 Java Agent、加载器接入和渲染路径。

| 优化 | 已匹配版本 | 实现 |
| --- | --- | --- |
| 动画图集可见性 | 1.7.10–26.3 | 按可见网格和精灵使用情况延后不可见动画的插值或上传，沿用原版动画时钟。重新可见时补齐当前动画相位，重载时作废旧图集记录。 |
| 实体立方体角点复用 | 1.7.10–26.3 | 每个立方体复用八个角点的缩放或姿态变换。旧版在编译模型显示列表时节省计算，现代路径在提交各面顶点前复用变换后的坐标。各面的 UV、法线和镜像顺序保持原版行为。 [模型补丁](../java/dev/bamboo/terrain/CubeCornerPatch.java) |
| 粒子四边形生成 | 1.10–26.3 | 旧版复用相机系数或四元数旋转结果。顶点布局匹配的现代路径一次预留四个顶点，连续写入位置、UV、颜色和光照。 [粒子补丁](../java/dev/bamboo/terrain/ParticleQuadPatch.java) |
| 地形朝向剔除 | 1.8–26.3 | 在编译网格时按朝向组织不透明四边形，提交时缩短确定背向的绘制范围。未知朝向和透明地形保留原来的提交语义。旧版只在 VBO 路径启用。 [地形补丁](../java/dev/bamboo/terrain/TerrainFacingPatch.java) |
| 区段编译遍历 | 1.15–26.3 | 参考钠（Sodium）用整数坐标循环遍历固定区段的做法。在现代 Agent 的原版入口，用单个整数索引遍历 `16 × 16 × 16` 个位置，复用可变坐标对象并保留原版访问顺序。 [区段补丁](../java/dev/bamboo/terrain/SectionTraversalPatch.java) · [Sodium 的区段遍历](https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/compile/tasks/ChunkBuilderMeshingTask.java#L89-L122) |

## 图集接入

- **1.7.10–1.12.2** 通过 LWJGL 2 渲染入口记录图集使用情况，覆盖 1.7.10 的显示列表和后续版本的 VBO。Android 的旧版入口由 MobileGL 后端启用。 [旧版图集补丁](../java/dev/bamboo/legacy/LegacyAtlasPatch.java) · [LWJGL 2 图集回归](../../android/docs/lwjgl2-compat.md#动画图集测试)
- **1.13–1.16.5** 保留精灵自身的帧与插值时钟，延后 `NativeImage` 的 mip 上传。纹理使用记录跟随实际上传的 VBO，首次重新使用前补传当前相位。 [NativeImage 图集补丁](../java/dev/bamboo/terrain/LegacyNativeAtlasPatch.java)
- **1.17–26.3** 按实际结构接入动画 ticker 或批量图集绘制，跟踪可见区段和直接使用的精灵。 [现代图集补丁](../java/dev/bamboo/terrain/AtlasPatch.java)

## 启用条件

可用且匹配的 Agent 在正常启动时自动接入。`-Dbamboo.terrain=off` 可关闭这些共享优化。
匹配依据是客户端映射、类结构和调用链。缺少官方映射的旧客户端用已校验的摘要选择内置符号。
遇到无法确认的结构时，对应优化保留原版路径。 [Agent 入口](../java/dev/bamboo/terrain/MinecraftAgent.java) · [旧版入口](../java/dev/bamboo/terrain/LegacyRendererAgent.java)

已接入的加载器发现钠（Sodium）或高清修复（OptiFine）时，Bamboo 让出共享渲染补丁。
模组内部开关由模组管理。区段编译遍历只在原版入口启用，以保留模组依赖的迭代器入口。
[模组检测](../java/dev/bamboo/atlas/AtlasMods.java) · [上游来源和致谢](../../README.md#渲染优化与致谢)

## 回归入口

- [Java 回归](../../scripts/core/test-java.sh) 覆盖旧版与现代类布局、实体顶点、图集可见性与重载。
- [区段编译与粒子顶点对照](../../scripts/core/test-section-compiler.sh) 比较同一原版客户端补丁前后的输出。
- [地形像素与深度对照](../../scripts/core/test-terrain-pixels.sh) 校验缩短绘制范围后的读回结果。

Android 专用的帧同步、LWJGL 兼容和渲染器优化见 Android 文档。 [帧同步](../../android/docs/frame-pacing.md) · [游戏宿主](../../android/docs/game-host.md) · [LWJGL 2 兼容](../../android/docs/lwjgl2-compat.md)
