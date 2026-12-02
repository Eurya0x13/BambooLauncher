import argparse
import hashlib
from http.client import IncompleteRead
import os
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


ROOT = Path(__file__).resolve().parents[2]
JAVA = ROOT / "core/java"
MAVEN = "https://repo.maven.apache.org/maven2"
MINECRAFT_LIBRARIES = "https://libraries.minecraft.net"

DEPENDENCIES = {
    "asm": (MAVEN, "org/ow2/asm/asm/9.11.1", "asm-9.11.1.jar",
            "ae4e6e10d59d0a1500317764b21881ad883f8550e33c66e6142f7032c6fb566c"),
    "tree": (MAVEN, "org/ow2/asm/asm-tree/9.11.1", "asm-tree-9.11.1.jar",
             "2b15c3c1b288a9fad3bb2cd6d988ba9521554914ed1f2a2029141fa3f483154a"),
    "commons": (MAVEN, "org/ow2/asm/asm-commons/9.11.1", "asm-commons-9.11.1.jar",
                "6a5095ec53726156a78b2cd2efd45bc4e877754eca7c234f61224a53d6bfa661"),
    "fabric": ("https://maven.fabricmc.net", "net/fabricmc/fabric-loader/0.16.14", "fabric-loader-0.16.14.jar",
               "9ed7b7f4197153ad97d71b4b9cd9148989e8f0c600934b035ce45f3ef003efc0"),
    "quilt": ("https://maven.quiltmc.org/repository/release", "org/quiltmc/quilt-loader/0.30.2", "quilt-loader-0.30.2.jar",
              "273033b1e92793e87f4800b02c6f3d8a89e14cbb71a8087a1f008837f24ab945"),
    "lwjgl": (MINECRAFT_LIBRARIES, "org/lwjgl/lwjgl/3.3.3", "lwjgl-3.3.3.jar",
              "dc9c7b2d48e8396d68895f8902ffa01e46253de44dfe927533ff09457ebfeec4"),
    "lwjgl-natives-linux": (MINECRAFT_LIBRARIES, "org/lwjgl/lwjgl/3.3.3",
                            "lwjgl-3.3.3-natives-linux.jar",
                            "e663738c519a06f6d659882fa8e4e09af7f10e921929ee5cc54a7587f62ed4c9"),
    "opengl": (MINECRAFT_LIBRARIES, "org/lwjgl/lwjgl-opengl/3.3.3", "lwjgl-opengl-3.3.3.jar",
               "5062da750e5f7ec89e27e8b67b7d40fa8c4b16890159e35f828116ce6c8eca1e"),
    "vulkan": (MINECRAFT_LIBRARIES, "org/lwjgl/lwjgl-vulkan/3.3.3", "lwjgl-vulkan-3.3.3.jar",
               "d7715b77abb79c02c2b1928c0b3686762deccfbfd36a4c676c170c1eb138de78"),
    "stb": (MINECRAFT_LIBRARIES, "org/lwjgl/lwjgl-stb/3.3.3", "lwjgl-stb-3.3.3.jar",
            "0cff7aa46ea9d70fcc20857015293ea80fbf21adcac34600c84da9b81a44ca93"),
    "launchwrapper": (MINECRAFT_LIBRARIES, "net/minecraft/launchwrapper/1.12", "launchwrapper-1.12.jar",
                      "57f402b626d16cc2705bf2a37add7adbb074f0ca3b3102fa6e23aa303dae682f"),
}


def dependency(cache, key):
    repository, directory, name, expected = DEPENDENCIES[key]
    path = cache / name
    if path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == expected:
        return path
    url = f"{repository}/{directory}/{name}"
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, timeout=30) as response:
                payload = response.read()
            break
        except (urllib.error.URLError, TimeoutError, IncompleteRead) as error:
            if attempt == 2 or (isinstance(error, urllib.error.HTTPError)
                                and error.code not in (408, 429, 500, 502, 503, 504)):
                raise RuntimeError(f"Failed to download {name} from {url}: {error}") from error
            time.sleep(2 ** attempt)
    if hashlib.sha256(payload).hexdigest() != expected:
        raise ValueError(f"Checksum mismatch for {name}")
    with tempfile.NamedTemporaryFile(dir=cache, delete=False) as output:
        pending = Path(output.name)
        output.write(payload)
    try:
        pending.replace(path)
    finally:
        pending.unlink(missing_ok=True)
    return path


def jdk(tool, *args):
    java_home = os.environ.get("JAVA_HOME")
    command = str(Path(java_home) / "bin" / tool) if java_home else tool
    subprocess.run([command, *map(str, args)], check=True)


def pack(path, root, classes, premain=None, license_file=None, resources=()):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as pending:
        staging = Path(pending.name)
    try:
        with ZipFile(staging, "w", ZIP_DEFLATED) as jar:
            if premain:
                manifest = f"Manifest-Version: 1.0\nPremain-Class: {premain}\n\n"
                jar.writestr(ZipInfo("META-INF/MANIFEST.MF"), manifest, ZIP_DEFLATED)
            for entry in sorted(classes):
                jar.writestr(ZipInfo(entry.relative_to(root).as_posix()), entry.read_bytes(), ZIP_DEFLATED)
            for entry in resources:
                jar.writestr(ZipInfo(entry.relative_to(JAVA).as_posix()), entry.read_bytes(), ZIP_DEFLATED)
            if license_file:
                jar.writestr(ZipInfo(license_file.name), license_file.read_bytes(), ZIP_DEFLATED)
        if not path.is_file() or staging.read_bytes() != path.read_bytes():
            staging.replace(path)
    finally:
        staging.unlink(missing_ok=True)


def embed_asm(classes, libraries):
    for library in libraries:
        with ZipFile(library) as jar:
            for name in jar.namelist():
                if name.startswith("org/objectweb/asm/") and name.endswith(".class"):
                    destination = classes / name
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    destination.write_bytes(jar.read(name))


def build(cache, output, bootstrap, android):
    cache.mkdir(parents=True, exist_ok=True)
    asm, tree, commons, fabric, quilt = (
        dependency(cache, key) for key in ("asm", "tree", "commons", "fabric", "quilt")
    )
    bamboo = JAVA / "dev/bamboo"
    atlas_sources = sorted((bamboo / "atlas").glob("*.java"))
    legacy_entry = bamboo / "terrain/LegacyRendererAgent.java"
    sources = [
        *atlas_sources, bamboo / "legacy/LegacyAtlas.java",
        *(source for source in (bamboo / "terrain").glob("*.java") if source != legacy_entry),
    ]
    compile_path = [asm, tree, fabric, quilt]
    with tempfile.TemporaryDirectory(prefix="bamboo-minecraft-agent-") as temporary:
        stage = Path(temporary)
        classes = stage / "classes"
        classes.mkdir()
        entry = "MinecraftAgent"
        if android:
            platform = ROOT / "android/java/dev/bamboo"
            startup = stage / "startup"
            startup.mkdir()
            sources.extend((platform / "terrain").glob("*.java"))
            sources.extend((platform / "input").glob("*.java"))
            jdk("javac", "--release", 8, "-d", startup, platform / "startup/StartupSignals.java",
                platform / "terrain/GpuHudSampler.java")
            pack(output.with_name("bamboo-startup.jar"), startup, startup.rglob("*.class"))
            compile_path.extend([dependency(cache, key) for key in ("lwjgl", "opengl", "vulkan")])
            compile_path.append(startup)
            entry = "LauncherAgent"
        jdk("javac", "--release", 17 if android else 16, "-cp", os.pathsep.join(map(str, compile_path)),
            "-d", classes, *sorted(sources))
        if android:
            (classes / "dev/bamboo/terrain/GpuHudSampler.class").unlink()
        embed_asm(classes, (asm, tree))
        tools = stage / "tools"
        tools.mkdir()
        relocator = os.pathsep.join(map(str, [asm, tree, commons, tools]))
        jdk("javac", "--release", 17, "-cp", relocator, "-d", tools, JAVA / "tools/RelocateAsm.java")
        relocated = stage / "relocated"
        jdk("java", "-cp", relocator, "RelocateAsm", classes, relocated)
        license_file = JAVA / "third_party/asm/ASM-LICENSE"
        mappings = (bamboo / "terrain/legacy-renderer-mappings.txt",)
        pack(output, relocated, relocated.rglob("*.class"), f"dev.bamboo.terrain.{entry}", license_file, mappings)
        bridges = relocated / "dev/bamboo/terrain"
        boot_classes = [
            *bridges.glob("NeoForgeBridge*.class"),
            *bridges.glob("AnimatedSprites*.class"),
            *bridges.glob("CubeCornerScratch*.class"),
            *bridges.glob("ParticleQuadScratch*.class"),
            *bridges.glob("TerrainFaceCulling*.class"),
            *(relocated / "dev/bamboo/legacy").glob("LegacyAtlas*.class"),
        ]
        if android:
            boot_classes.append(bridges / "NeoForgeCpu.class")
        pack(bootstrap, relocated, boot_classes)
        if not android:
            legacy = stage / "legacy"
            legacy.mkdir()
            legacy_path = os.pathsep.join(map(str, [asm, tree, dependency(cache, "launchwrapper")]))
            jdk("javac", "--release", 8, "-sourcepath", JAVA, "-cp", legacy_path, "-d", legacy,
                legacy_entry, *(bamboo / "terrain" / f"{name}.java" for name in
                                ("CubeCornerScratch", "ParticleQuadScratch", "TerrainFaceCulling")),
                *atlas_sources, *sorted((bamboo / "legacy").glob("*.java")))
            embed_asm(legacy, (asm, tree))
            legacy_relocated = stage / "legacy-relocated"
            jdk("java", "-cp", relocator, "RelocateAsm", legacy, legacy_relocated, "dev/bamboo/legacy/asm/")
            pack(output.with_name("bamboo-legacy-renderer.jar"), legacy_relocated,
                 legacy_relocated.rglob("*.class"), "dev.bamboo.terrain.LegacyRendererAgent", license_file, mappings)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("cache", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("bootstrap", nargs="?", type=Path)
    parser.add_argument("--android", action="store_true")
    args = parser.parse_args()
    build(args.cache.resolve(), args.output.resolve(),
          (args.bootstrap or args.output.with_name("bamboo-neoforge-bootstrap.jar")).resolve(), args.android)
