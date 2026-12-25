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
