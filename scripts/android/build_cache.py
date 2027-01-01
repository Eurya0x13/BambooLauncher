"""Local fast-build cache. Never used to establish trust in a downloaded artifact."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def identity(path):
    info = path.stat()
    return [str(path.resolve()), info.st_dev, info.st_ino, info.st_size,
            info.st_mtime_ns, info.st_ctime_ns]


def save(path, data):
    with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False) as tmp:
        json.dump(data, tmp, sort_keys=True)
    Path(tmp.name).replace(path)


def load(path):
    try:
        return json.loads(path.read_bytes())
    except (FileNotFoundError, ValueError):
        return None


def digest(path):
    """Memoize large local files only. ctime detects edits with restored mtime."""
    directory = os.getenv("BAMBOO_FAST_CACHE")
    if not directory or path.stat().st_size < 1024 * 1024:
        with path.open("rb") as stream:
            return hashlib.file_digest(stream, "sha256").hexdigest()

    info = identity(path)

    # Do not accumulate entries for random APK staging paths.
    if not path.is_symlink() and any(p.startswith("build.") for p in path.parts):
        with path.open("rb") as stream:
            return hashlib.file_digest(stream, "sha256").hexdigest()

    memo = Path(directory) / "digests" / hashlib.sha256(os.fsencode(info[0])).hexdigest()
    data = load(memo)

    if (isinstance(data, list) and len(data) == 2 and data[0] == info
            and isinstance(data[1], str) and len(data[1]) == 64):
        return data[1]

    with path.open("rb") as stream:
        result = hashlib.file_digest(stream, "sha256").hexdigest()

    if info != identity(path):
        raise RuntimeError(f"Input changed while hashing {path}")

    memo.parent.mkdir(parents=True, exist_ok=True)
    save(memo, [info, result])

    return result


def manifest(paths):
    rows = []
    for root in paths:
        if root.is_dir():
            files = sorted(p for p in root.rglob("*") if p.is_file()
                           and ".git" not in p.parts and "__pycache__" not in p.parts)
        else:
            files = [root]

        rows.append([str(root), [[str(p.relative_to(root)), digest(p)] for p in files]])

    return rows


def key(inputs):
    env = {k: os.getenv(k) for k in (
        "JAVA_HOME", "JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "JDK_JAVAC_OPTIONS",
        "_JAVA_OPTIONS", "SOURCE_DATE_EPOCH", "CFLAGS", "CXXFLAGS", "LDFLAGS",
        "CC_FOR_BUILD", "CMAKE_GENERATOR", "ANDROID_NDK_HOME", "LANG", "LC_ALL")}
    files = manifest([Path(__file__), *map(Path, inputs)])
    return hashlib.sha256(json.dumps([env, files]).encode()).hexdigest()


def jobs(cpus, available_mib):
    # Terracotta runs separately. Budget the two parallel native branches
    # alongside the launcher, leaving two logical CPUs for the JVM and I/O.
    budget = min(cpus, max(1, available_mib // 512), 24)
    native = min(6, max(1, budget // 4))
    room = min(4, max(1, budget // 3))
    rust = min(8, max(1, budget - 2 * native - max(1, budget // 8)))
    return rust, native, room


def job_budget():
    cpus = len(os.sched_getaffinity(0))
    available = next(int(row.split()[1]) * 1024 for row in
                     Path("/proc/meminfo").read_text().splitlines()
                     if row.startswith("MemAvailable:"))
    group = Path("/sys/fs/cgroup")

    if (group / "cpu.max").exists():
        quota, period = (group / "cpu.max").read_text().split()
        if quota != "max":
            cpus = min(cpus, max(1, int(quota) // int(period)))

    if (group / "memory.max").exists():
        limit = (group / "memory.max").read_text().strip()
        if limit != "max":
            available = min(available, int(limit) - int((group / "memory.current").read_text()))

    return jobs(cpus, available // (1024 * 1024))


def main(action, *args):
    if action == "jobs":
        print(*job_budget())
    elif action == "tools":
        tools = ["ninja", "cmake", "javac", "zig"]
        if not (os.getenv("BAMBOO_VULKAN_PROBE_DRIVER_DIR") or os.getenv("BAMBOO_KOPPER_ARCHIVE")):
            tools.append("meson")

        print(key([*args, *(shutil.which(t) or t for t in tools)]))

        for tool in tools:
            version = "version" if tool == "zig" else "--version"
            print(subprocess.check_output([tool, version], text=True).splitlines()[0])
    elif action == "key":
        print(key(args))
    elif action == "digest":
        print(digest(Path(args[0])))
    elif action == "verify":
        sys.exit(0 if digest(Path(args[0])) == args[1] else 1)
    elif action == "check":
        directory = Path(args[0])
        stamp = directory / "outputs.json"
        if (not stamp.is_file() or not (directory / "files").is_dir()
                or load(stamp) != manifest([directory / "files"])):
            sys.exit(1)
    elif action == "seal":
        directory = Path(args[0])
        save(directory / "outputs.json", manifest([directory / "files"]))
    else:
        raise ValueError(action)


if __name__ == "__main__":
    main(*sys.argv[1:])
