"""Generate the launcher host's incremental build from the probe's Clang command."""

import hashlib
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import time

from build_timing import finish


def sync(source, target):
    if target.is_file() and source.read_bytes() == target.read_bytes():
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)


def quote(args):
    return shlex.join(map(str, args)).replace("$", "$$")


def path(value):
    return str(value).replace("$", "$$").replace(" ", "$ ").replace(":", "$:")


def build(work, stage, compat, ndk, clang, *args):
    # Fast builds already have a verified, stable GLFW include/source tree.
    # Only rewrite the random staging prefix for the remaining inputs.
    glfw = stage / "glfw-3.4"
    if glfw.is_symlink() and os.getenv("BAMBOO_FAST_CACHE"):
        args = tuple(a.replace(str(glfw), str(glfw.resolve())) for a in args)
    else:
        for folder in ("include", "src"):
            dest = work / glfw.name / folder
            for old in dest.rglob("*"):
                if old.is_file() and not (stage / old.relative_to(work)).exists():
                    old.unlink()

            for item in (glfw / folder).rglob("*"):
                if item.is_file():
                    sync(item, work / item.relative_to(stage))

    sync(stage / "lwjgl-natives.inc", work / "lwjgl-natives.inc")
    native = stage / "lib/arm64-v8a"
    for name in ("libswappy.so", "libtuningfork.so"):
        if (native / name).is_file():
            sync(native / name, work / name)

    if args[-2:] != ("-o", str(native / "libbamboo_game.so")):
        raise ValueError("Unexpected game host output")

    args = [a.replace(str(native), str(work)).replace(str(stage), str(work)) for a in args[:-2]]
    sources = [a for a in args if a.endswith(".c")]
    flags, link, libs = [], [], []
    options = iter(args)

    for arg in options:
        if arg in ("-I", "-L"):
            arg += next(options)

        if arg == str(work / "legacy-gl.o"):
            arg = "legacy-gl.o"

        if arg.endswith(".c"):
            continue

        if arg.startswith(("-I", "-D", "-std=", "-ffile-prefix-map=")):
            flags.append(arg)
        elif arg.startswith(("-Wl,", "-l", "-L")) or arg.endswith((".a", ".o")):
            if arg.endswith(".a"):
                sync(Path(arg), work / Path(arg).name)
                arg = str(work / Path(arg).name)
            libs.append(arg)
        elif arg == "-shared":
            link.append(arg)
        else:
            flags.append(arg)
            link.append(arg)

    # Tool versions participate in Ninja's command hash, including in-place updates.
    zig = shutil.which("zig")
    if not zig:
        raise RuntimeError("zig not found")

    tool_id = hashlib.sha256((ndk / "source.properties").read_bytes() +
                             subprocess.check_output([clang, "--version"])).hexdigest()

    if os.getenv("BAMBOO_FAST_CACHE"):
        tool_id += hashlib.sha256(
            (Path(os.environ["BAMBOO_FAST_CACHE"]) / "tools").read_bytes()).hexdigest()

    zig_id = subprocess.check_output([zig, "version"], text=True).strip()
    lines = [
        "rule cc",
        "  description = CC $out",
        f"  command = {quote([clang, *flags])} -MMD -MF $out.d -c $in -o $out # {tool_id}",
        "  depfile = $out.d",
        "  deps = gcc",
        "rule zig",
        "  description = ZIG $out",
        f"  command = {quote([zig, 'build-obj', compat / 'compat.zig'])} -lc -O ReleaseFast -fPIC "
        f"-target aarch64-linux-android -femit-bin=$out # {zig_id}",
        "rule link",
        "  description = LINK $out",
        f"  command = {quote([clang, *link])} $in {quote(libs)} -o $out # {tool_id}",
    ]
    zig_inputs = sorted([*compat.glob("*.zig"), *compat.glob("*.glsl")])

    lines.append("build legacy-gl.o: zig " + " ".join(map(path, zig_inputs)))
    objects = []
    for i, source in enumerate(sources):
        obj = f"{i}-{Path(source).stem}.o"
        lines.append(f"build {obj}: cc {path(source)}")
        objects.append(obj)

    deps = [arg for arg in libs if arg.endswith((".a", ".o"))]
    deps.extend(arg.split("=", 1)[1] for arg in libs if arg.startswith("-Wl,--version-script="))
    deps.extend(work / f"lib{arg[2:]}.so" for arg in libs if arg in ("-lswappy", "-ltuningfork"))
    lines.append("build libbamboo_game.so: link " + " ".join(objects) + " | " +
                 " ".join(map(path, deps)))
    (work / "build.ninja").write_text("\n".join(lines) + "\n")
    env = os.environ.copy()
    env.setdefault("ZIG_GLOBAL_CACHE_DIR", str(work / "zig-global"))
    env.setdefault("ZIG_LOCAL_CACHE_DIR", str(work / "zig-local"))
    log = work / ".ninja_log"
    offset = log.stat().st_size if log.exists() else 0
    start = time.time()

    subprocess.run(["ninja", "-C", work, "-j", os.getenv("BAMBOO_ANDROID_BUILD_JOBS") or "4",
                    "libbamboo_game.so"], check=True, env=env)
    finish("probe.ninja", start)

    if os.getenv("BAMBOO_BUILD_TIMING") == "1" and log.exists():
        with log.open("rb") as stream:
            stream.seek(offset if log.stat().st_size >= offset else 0)

            for line in stream:
                fields = line.split(b"\t")
                if len(fields) >= 4 and fields[3] == b"libbamboo_game.so":
                    finish("probe.ninja.link",
                           time.time() - (int(fields[1]) - int(fields[0])) / 1000)

    shutil.copyfile(work / "libbamboo_game.so", native / "libbamboo_game.so")


if __name__ == "__main__":
    build(*map(Path, sys.argv[1:5]), *sys.argv[5:])
