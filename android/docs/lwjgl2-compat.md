# LWJGL 2 的 Zig 兼容层

## 首版范围

首版针对 ARM64 Android 上的原版 Minecraft 1.12.2 和随版本发布的 LWJGL 2.9.4。使用现有 GLFW 窗口、单个默认 EGL Context、开启 VBO 和原版资源包。验收场景是主菜单和单人世界，覆盖地形、常见实体、光照、雾、透明纹理和 HUD。

Zig 层给 MobileGL 补齐这些场景所需的桌面 OpenGL 语义。着色器执行、缓冲区、纹理、帧缓冲和最终 EGL 交换由同一 MobileGL Context 提供。GLFW 创建 OpenGL 4.3 Core Context，管理 Surface 和游戏请求的交换间隔。

关闭 VBO 的世界渲染、末地传送门的纹理坐标生成、特殊材质组合、使用旧 GLSL 内建变量的后处理、模组和共享 Context 属于后续范围。标准 APK 默认打包这套兼容层。

## 待办和放行条件

每项先过独立测试，再做对应的真机验收。通过后勾选。

### 已完成

- [x] **渲染基础。** 原生入口清单、Zig 函数表与矩阵、VBO、帧缓冲、固定管线、显示列表和即时模式。[接口范围测试](#接口范围测试)
- [x] **绘制优化。** 缓存着色器变体、绘制状态、雾和方向光参数。复用临时顶点缓冲与显示列表几何，减少即时模式拷贝，共享交错顶点的 VBO 绑定。[几何绘制测试](#几何绘制测试)
- [x] **Android 宿主。** ARM64 验证包、游戏 VSync、暂停时提前解绑和同进程 Surface 重建。[Surface 生命周期](game-host.md#surface-生命周期)
- [x] **旧版绑定和动画图集。** LWJGL 2.9.1 接入共用 Java/JNI 绑定。动画图集按可见性延后上传，覆盖 1.7.10 显示列表和 1.8–1.12.2 VBO 路径。[图集测试](#动画图集测试)
- [x] **跳过不可见动画的像素插值。** 共用路径继续推进时钟，重新绘制前补算最新有效相位。覆盖重复关键帧和资源重载。[Sodium 0.6.13 动画更新](https://github.com/CaffeineMC/sodium/blob/320aad8b70bf22254452872c7e9443c8b55efbc5/common/src/main/java/net/caffeinemc/mods/sodium/mixin/features/textures/animations/tracking/SpriteContentsTickerMixin.java#L33-L52) - [图集测试](#动画图集测试)
- [x] **缩小可见动画的纹理上传量。** MobileGL 稀疏打包回退时，每级 mip 可按脏区分成两块提交。验收覆盖 1.12.2 的 GLES 提交字节和各级纹理读回。[MobileGL 独立测试](../../test/android/native/cpp/mobilegl_packed_upload_test.cpp)
- [x] **修复离屏绘制中的 PBO 纹理更新卡死。** 当前批次已采样的纹理改用客户端内存做原地更新。V2239A 上的原版 1.8 通过了前台上屏和同进程 Surface 重建，独立图集用例核对了 5 级 mip 的像素。[上传路径测试](../../test/android/native/cpp/mobilegl_sampled_texture_upload_test.cpp)
- [x] **共享显示列表的静态 VBO。** 小快照按偏移写入共享缓冲页，最后一个引用释放时删除。测试覆盖重定义、删除、独立缓冲回退和 1.7.10 的 Surface 重建。[显示列表测试](#显示列表测试)
- [x] **显示列表的相邻绘制合批。** 固定管线下，同页、同布局的完整独立图元按调用顺序合并，状态切换前提交。独立测试覆盖嵌套、索引重排与回退，1.7.10 真机核对了像素和绘制提交次数。[显示列表测试](#显示列表测试)
- [x] **旧版退出状态。** 传回 JVM 的原始退出码。1.8.9 和 1.12.2 真机保存后正常退出，非零退出码显示具体错误。[宿主退出回调](../game/host/jvm.c)
- [x] **F3。** 1.8.9 和 1.12.2 显示 Android 提供的 SoC 型号和逻辑核心数，合批 1.8–1.12.2 的纯 ASCII 文字。1.12.2 显示校准后的游戏 CPU 占用和 GPU 计时估算。GPU 每秒最多采样一次，开关 F3 也遵守此间隔。结果未就绪时显示最近一次的有效读数。[硬件适配](../java/dev/bamboo/legacy/LegacyHardwareAgent.java) - [文字合批](../java/dev/bamboo/legacy/DebugTextPatch.java)

## 接口范围测试

[独立测试](../../test/android/java/LegacyGlScopeTest.java)校验两个 JAR 的摘要和原生入口归属。传入原版 1.12.2 客户端 JAR、发布版本使用的 LWJGL 2 JAR，以及验证构建锁定的 MobileGL 源码中的 `GetProcAddress.cpp`。

```sh
java --class-path "$ASM_JAR" test/android/java/LegacyGlScopeTest.java \
    "$CLIENT_JAR" "$LWJGL2_JAR" "$MOBILEGL_SOURCE/MobileGL/MG_Impl/GetProcAddress.cpp" \
    android/third_party/lwjgl2/zig-gl-entries.txt
```

检查范围内的其他版本时传入对应的原版 JAR，并在命令末尾加官方版本清单 `downloads.client.sha1`。1.8 至 1.8.9 使用 161 个原生 GL 入口，1.9 至 1.12.2 使用 163 个。1.7.10 使用 157 个入口，其中四个由未启用的遮挡查询分支调用。各版本有两个末地传送门使用的纹理坐标生成入口待支持。

## 动画图集测试

传入原版客户端 JAR、官方版本清单中的 SHA-1、游戏依赖目录和 Android 构建的 Java 资源缓存。最后两个参数可以按 JAR 和摘要成对重复，用同一条命令检验 1.7.10 的显示列表及 1.8 至 1.12.2 的 VBO 路径。

传入 1.8.9 和 1.12.2 可运行原版与补丁的动画像素校验，覆盖隐藏时钟、首次可见、重复帧索引和重载。

```sh
dir=target/lwjgl2-compat/atlas-test
mkdir -p "$dir/classes"
bash scripts/android/lwjgl2/build-hardware-agent.sh "$GAME_ASSETS" "$dir/agent.jar"
javac --release 17 -cp "$dir/agent.jar" -d "$dir/classes" test/android/java/LegacyAtlasTest.java
java -ea -Xverify:all -cp "$dir/classes:$dir/agent.jar:$GAME_LIBRARIES/*" \
    dev.bamboo.legacy.LegacyAtlasTest "$CLIENT_JAR" "$CLIENT_SHA1"
```

F3 验证可使用相同的原版 JAR 与摘要参数。类路径需同时提供验证包的 LWJGL 2 绑定和 ASM 依赖。

```sh
classpath="$dir/classes:$dir/agent.jar:$LWJGL2_JAR:$GAME_LIBRARIES/*:$GAME_ASSETS/asm-9.6.jar:$GAME_ASSETS/asm-tree-9.6.jar"
javac --release 17 -cp "$classpath" -d "$dir/classes" test/android/java/LegacyDebugTextTest.java
java -ea -Xverify:all -cp "$classpath" \
    dev.bamboo.legacy.LegacyDebugTextTest "$CLIENT_JAR" "$CLIENT_SHA1"
```

## 函数表和矩阵测试

```sh
zig test -lc --dep legacy_gl -Mroot=test/android/zig/legacy_gl_matrix.zig \
    -Mlegacy_gl=android/game/lwjgl2/compat/compat.zig
```

## 几何绘制测试

主机需支持 OpenGL 4.3 Core、`GL_ARB_buffer_storage`、Mesa EGL 和桌面 OpenGL 开发库。三个命令分别验证持续映射、缺少映射入口和映射失败时的路径。

```sh
mkdir -p target/lwjgl2-compat
zig build-obj android/game/lwjgl2/compat/compat.zig -lc -O ReleaseFast -fPIC \
    -femit-bin=target/lwjgl2-compat/geometry-host.o
cc -std=c11 -Wall -Wextra -Werror -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_geometry.c target/lwjgl2-compat/geometry-host.o \
    -lEGL -lGL -lm -o target/lwjgl2-compat/geometry-test
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 target/lwjgl2-compat/geometry-test
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 target/lwjgl2-compat/geometry-test --no-map
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 target/lwjgl2-compat/geometry-test --fail-map
```

## 固定管线测试

复用上述构建的 `geometry-host.o`，单独运行固定管线用例。测试用像素和 GL 调用计数验证程序复用、动态参数、应用着色器状态隔离及通用程序回退。

```sh
cc -std=c11 -Wall -Wextra -Werror -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_fixed.c target/lwjgl2-compat/geometry-host.o \
    -lEGL -lGL -lm -o target/lwjgl2-compat/fixed-test
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 target/lwjgl2-compat/fixed-test
```

## 显示列表测试

复用上述构建的 `geometry-host.o`，单独运行显示列表用例。测试检查共享缓冲的分配与生命周期、重定义及删除后的像素、连续与逆序的绘制合批，并验证状态变化、图元边界和跨页回退。

```sh
cc -std=c11 -Wall -Wextra -Werror -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_lists.c target/lwjgl2-compat/geometry-host.o \
    -lEGL -lGL -lm -o target/lwjgl2-compat/lists-test
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 target/lwjgl2-compat/lists-test
```

## 即时模式测试

复用上述构建的 `geometry-host.o`。用例检查实际上传字节数、图元中途改变属性、此前顶点的像素以及平面着色。

```sh
cc -std=c11 -Wall -Wextra -Werror -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_immediate.c target/lwjgl2-compat/geometry-host.o \
    -lEGL -lGL -lm -o target/lwjgl2-compat/immediate-test
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 target/lwjgl2-compat/immediate-test
```

## LWJGL 2 初始化测试

用验证包实际生成的 JAR 加载 Mesa Context。用例覆盖能力初始化、F3 文字合批和 GPU 查询限频。编译后的测试类和 LWJGL 2 位于同一类加载器。

```sh
bash scripts/android/lwjgl2/prepare.sh \
    "$LWJGL2_JAR" target/lwjgl2-compat/zig-java "$ASM_JAR"
JDK="$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")"
cc -std=c11 -Wall -Wextra -Werror -Wno-unused-parameter -shared -fPIC \
    -I "$JDK/include" -I "$JDK/include/linux" -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_capabilities_jni.c target/lwjgl2-compat/geometry-host.o \
    -lEGL -lGL -lm -o target/lwjgl2-compat/liblwjgl.so
classes=target/lwjgl2-compat/test-classes
jar=target/lwjgl2-compat/zig-java/bamboo-lwjgl2.jar
mkdir -p "$classes"
javac -cp "$jar" -d "$classes" test/android/java/LegacyGlCapabilitiesTest.java
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 java -Xverify:all \
    -Dorg.lwjgl.librarypath="$PWD/target/lwjgl2-compat" -cp "$classes:$jar" LegacyGlCapabilitiesTest
```

## Android 验证包

Zig 构建使用 0.16.0。以下组合用系统 EGL 观察游戏请求的 VSync，无需改变游戏的限帧实现。

```sh
BAMBOO_ANDROID_FRAME_BASELINE=system-egl \
    bash scripts/android/build-validation.sh target/android-validation
```
