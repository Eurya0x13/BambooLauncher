"""Collect the APK payload once for both fast-build fingerprinting and packaging."""

from hashlib import sha256
import json
from pathlib import Path
import shutil
import struct
import sys
import time

from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

from build_cache import digest
from build_timing import finish


def verify_guest_images(worker, native):
    with ZipFile(worker) as archive:
        rows = archive.read("bamboo-glibc/glibc-libs.tsv").decode("ascii").splitlines()
    for row in rows:
        _, name, expected = row.split("\t")
        if Path(name).name != name or sha256((native / name).read_bytes()).hexdigest() != expected:
            raise ValueError(f"Guest library does not match SDK catalog: {name}")


def payload(staging, project, game_assets, baseline, frame_timeline):
    files = []

    def add(source, name, compression=ZIP_DEFLATED):
        files.append((source, name, compression))

    third_party = project / "android/third_party"
    native_lib = "lib/arm64-v8a/libbamboo_launcher.so"
    native = staging / "lib/arm64-v8a"

    verify_guest_images(staging / "glibc-worker-native.jar", native)
    add(staging / "classes.dex", "classes.dex")
    add(staging / native_lib, native_lib)

    for library in sorted(native.glob("*.so")):
        name = str(library.relative_to(staging))
        if name != native_lib:
            add(library, name)

    runtimes = game_assets / "runtimes"
    catalog = runtimes / "runtimes.sha256"

    for line in catalog.read_text().splitlines():
        _, name = line.split("  ", 1)
        add(runtimes / name, "assets/runtimes/" + name, ZIP_STORED)

    add(catalog, "assets/runtimes/" + catalog.name)

    for version in ("6.4.5", "6.6.5"):
        name = f"oshi-android-{version}.jar"
        add(game_assets / name, f"assets/game/{name}")

    add(staging / "bamboo-terrain.jar", "assets/game/bamboo-terrain.jar")
    add(staging / "bamboo-neoforge-bootstrap.jar", "assets/game/bamboo-neoforge-bootstrap.jar")
    add(staging / "bamboo-startup.jar", "assets/game/bamboo-startup.jar")
    add(project / "core/java/third_party/asm/ASM-LICENSE", "assets/licenses/terrain/ASM-LICENSE")
    legacy = staging / "lwjgl2/bamboo-lwjgl2.jar"
    add(legacy, "assets/game/lwjgl2/" + legacy.name)
    add(staging / "lwjgl2/bamboo-lwjgl2-hardware.jar",
        "assets/game/lwjgl2/bamboo-lwjgl2-hardware.jar")
    add(game_assets / "lwjgl2/LWJGL2-LICENSE.txt", "assets/licenses/lwjgl2/LWJGL2-LICENSE.txt")

    for dependency in ("lwjgl3", "jna", "sdl3", "openal"):
        for notice in sorted((native / (dependency + "-notices")).iterdir()):
            add(notice, f"assets/licenses/{dependency}/{notice.name}")

    for notice in sorted((native / "vulkan-notices").glob("*")):
        add(notice, f"assets/licenses/vulkan/{notice.name}")

    if (native / "libMobileGL.so").is_file():
        notices = native / "mobilegl-notices"
        for notice in sorted(notices.rglob("*")):
            if notice.is_file():
                add(notice, "assets/licenses/mobilegl/" + notice.relative_to(notices).as_posix())

    if (native / "libswappy.so").is_file():
        for notice in sorted((native / "swappy-notices").iterdir()):
            add(notice, "assets/licenses/swappy/" + notice.name)

    filament_notices = native / "filament-notices"
    if filament_notices.is_dir():
        for name in ("LICENSE", "NOTICE"):
            add(filament_notices / name, "assets/licenses/filament/" + name)

    tuner_assets = native / "performance-tuner"
    if tuner_assets.is_dir():
        for asset in sorted(tuner_assets.rglob("*")):
            if asset.is_file():
                add(asset, "assets/" + asset.relative_to(tuner_assets).as_posix())

    if baseline:
        metadata = {"schema_version": 1, "baseline": baseline, "native_sha256": {}}
        if (native / "swappy-notices/fence-status.patch").is_file():
            metadata["qa_fence_status"] = True

        if (native / "swappy-notices/fence-trace.patch").is_file():
            metadata["fence_trace"] = True

        if tuner_assets.is_dir():
            metadata["performance_tuner"] = True

        if frame_timeline:
            metadata["frame_timeline"] = True

        for library in sorted(native.glob("*.so")):
            metadata["native_sha256"][library.name] = sha256(library.read_bytes()).hexdigest()

        (staging / "frame-baseline.json").write_text(json.dumps(metadata, indent=2) + "\n")
        add(staging / "frame-baseline.json", "assets/game/frame-baseline.json")

    for name in ("LICENSE", "NOTICE", "android-no-tun.patch", "Cargo.lock"):
        add(third_party / "terracotta" / name, "assets/licenses/terracotta/" + name)

    add(project / "scripts/android/prepare-terracotta.sh",
                  "assets/licenses/terracotta/prepare-terracotta.sh")

    for license_file in (third_party / "lwjgl").glob("*LICENSE*"):
        add(license_file, "assets/licenses/" + license_file.name)

    bridge = staging / "glibc-worker-native.jar"
    add(bridge, "assets/game/" + bridge.name)

    for license_file in sorted((staging / "glibc-licenses").iterdir()):
        add(license_file, "assets/licenses/glibc-worker/" + license_file.name)

    if (staging / "glibc-worker-probe.jar").is_file():
        for name in ("glibc-worker-native.jar", "glibc-worker-probe.jar"):
            add(staging / name, "assets/tests/glibc/" + name)
        add(game_assets / "lz4-java-1.8.0.jar", "assets/tests/glibc/lz4-java-1.8.0.jar")

    for font in ("GoogleSans-Regular.ttf", "GoogleSans-SemiBold.ttf"):
        add(project / "ui/assets/fonts/google-sans" / font, "assets/" + font)

    return files


def fingerprint(files, inputs):
    # Ignore staging paths and mtimes. Names, order and compression affect
    # the archive just as much as the contents of each entry.
    rows = [(name, mode, digest(source)) for source, name, mode in files]
    return sha256(json.dumps([[digest(p) for p in inputs], rows]).encode()).hexdigest()


def matches(apk, key):
    stamp = apk.with_suffix(".apk.sha256")
    if not apk.is_file() or not stamp.is_file():
        return False
    fields = stamp.read_bytes().split()
    return len(fields) == 2 and fields[0] == key.encode() and fields[1] == digest(apk).encode()


def append_aligned(archive, source, name):
    # Android's 0xd935 alignment field contains a uint16 alignment and zero padding.
    # The staging APK is seekable and well below the ZIP64 threshold.
    info = ZipInfo.from_file(source, name)
    info.compress_type = ZIP_STORED
    alignment = 16384 if name.endswith(".so") else 4

    # ZIP local header and name
    offset = archive.fp.tell() + 30 + len(info.filename.encode("utf-8"))

    if offset % alignment:
        padding = -(offset + 6) % alignment
        info.extra = struct.pack("<HHH", 0xd935, 2 + padding, alignment) + bytes(padding)

    with source.open("rb") as src, archive.open(info, "w") as dst:
        shutil.copyfileobj(src, dst, 1024 * 1024)


def main(stage, project, assets, baseline, timeline, profile, tools, cached):
    stage, project, tools = map(Path, (stage, project, tools))
    unsigned = stage / "unsigned.apk"
    files = payload(stage, project, Path(assets), baseline, timeline == "1")

    if profile == "fast":
        files = [(source, name, ZIP_STORED if name.endswith(".so") else mode)
                 for source, name, mode in files]

    if cached:
        apk = Path(cached)
        start = time.time()
        key = fingerprint(files, [
            unsigned, Path(__file__), Path(__file__).with_name("build-validation.sh"),
            tools / "zipalign", tools / "apksigner", tools / "lib/apksigner.jar",
            apk.parent / "validation.jks",
        ])

        finish("package.fingerprint", start)
        start = time.time()
        hit = matches(apk, key)
        finish("package.check", start)

        if hit:
            (stage / "reuse-apk").touch()
            return

        (stage / "apk-key").write_text(key + " ")

    start = time.time()
    with ZipFile(unsigned, "a", compression=ZIP_DEFLATED) as archive:
        for source, name, mode in files:
            if profile == "fast" and mode == ZIP_STORED:
                append_aligned(archive, source, name)
                continue
            archive.write(source, name, mode)

    finish("package.zip", start)


if __name__ == "__main__":
    main(*sys.argv[1:])
