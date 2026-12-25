# 首页地景资源

这里保存 Bamboo 首页原型中五个原创地景的离线烘焙结果。应用内嵌这些文件，启动和切换地景均可离线完成。
场景键为 `spruce`、`frost`、`mesa`、`sakura`、`autumn`，已保存的实例通过键关联地景。

- 每个 `*.mesh.gz` 解压后依次是 36 × 36 的地表高度、288 × 288 的植被接触阴影和四边形记录。
  前两张图各占每像素一个字节。每条记录为 21 个小端 `f32`，依次是原点和材质码、两条边向量、
  RGB 颜色、四个顶点的天光和日照。动态动物与粒子在运行时绘制。
- `flora.rgba` 是 13 层 16 × 16 的 RGBA8 纹理，按层连续排列。
- 每处地景有浅色、深色两套带透明通道的 WebP。小图用于实例库，大图用于场景就绪前和静态回退。

[数据读取与上传](../src/terrain/gpu.rs)和[顶点声明](../src/terrain/scene.wgsl)必须同步。
更换资源后运行 `cargo test --profile fast -p bamboo-ui-home` 并检查日夜两种模式下的远近景。

## 桌面端地景预览

`desktop/` 的 20 张预览图包含改造后的地景建筑。原目录中的预览仍供 Android 使用。
更改建筑或相机后，在有图形设备的桌面环境中，从仓库根目录运行以下命令。
测试以透明背景输出五处地景的昼夜画面，编码前按预乘透明度缩放，避免边缘出现黑线。

```sh
BAMBOO_BAKE_PREVIEWS=1 cargo test --profile fast -p bamboo-ui-home --lib \
    transparent_preset_previews -- --ignored
root=target/scene-assets
mkdir -p "$root/desktop"
for image in "$root"/*.bgra; do
    stem=$(basename "$image" .bgra)
    for box in 768:720 320:300; do
        name=$stem
        quality=89
        if [ "$box" = 320:300 ]; then
            name="$stem-small"
            quality=91
        fi
        filters="format=gbrap,premultiply=inplace=1,scale=$box:flags=lanczos"
        ffmpeg -nostdin -v error -y -threads 2 -filter_threads 2 -f rawvideo \
            -pixel_format bgra -video_size 1536x1440 -i "$image" \
            -vf "$filters,unpremultiply=inplace=1,format=bgra" -frames:v 1 \
            -c:v libwebp -quality "$quality" -compression_level 6 "$root/desktop/$name.webp"
    done
done
```

核对 `target/scene-assets/desktop/` 中各地景的取景、色调和透明边缘后，
将对应 WebP 更新到 `crates/ui-home/assets/desktop/`。构建和运行启动器时无需 FFmpeg。

## 无损重压网格

网格使用标准 gzip 格式。离线重压需要 Python 包 `zopfli==0.4.3`，应用构建和运行均无需安装。
在仓库根目录执行以下命令，将结果写入 `target/mesh/`。校验通过后可替换对应资源。

```sh
python3 - <<'PY'
from gzip import decompress
from pathlib import Path
from zopfli.gzip import compress

out = Path("target/mesh")
out.mkdir(parents=True, exist_ok=True)
for path in Path("crates/ui-home/assets").glob("*.mesh.gz"):
    mesh = decompress(path.read_bytes())
    packed = compress(mesh, numiterations=15)
    assert decompress(packed) == mesh
    (out / path.name).write_bytes(packed)
PY
```
