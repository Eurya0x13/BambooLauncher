"""Prepare the local Cargo patches before Cargo resolves the main workspace."""

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import urllib.request


ROOT = Path(__file__).resolve().parents[2]
STAMP = ".bamboo-source"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def tree_digest(root):
    """Detect missing or changed files without rewriting a valid source tree."""
    result = hashlib.sha256()
    for file in sorted(root.rglob("*")):
        if file.is_symlink():
            raise ValueError(f"unexpected symlink {file}")
        if file.is_file() and file != root / STAMP:
            result.update(file.relative_to(root).as_posix().encode() + b"\0")
            result.update(hashlib.sha256(file.read_bytes()).digest())
    return result.hexdigest()


def archive_for(name, spec, cache, offline):
    filename = f"{name}-{spec['version']}.crate"
    archive = cache / "archives" / filename
    expected = spec["sha256"]
    if archive.is_file() and digest(archive.read_bytes()) == expected:
        return archive

    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    registry = home / "registry/cache"
    for candidate in registry.glob(f"*/{filename}"):
        data = candidate.read_bytes()
        if digest(data) == expected:
            break
    else:
        if offline:
            raise ValueError(f"{filename} unavailable or invalid in offline mode")
        print(f"Downloading {filename}", file=sys.stderr)
        url = f"https://static.crates.io/crates/{name}/{filename}"
        with urllib.request.urlopen(url, timeout=60) as response:
            data = response.read()
        if digest(data) != expected:
            raise ValueError(f"SHA-256 mismatch for {filename}")

    archive.parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        part = Path(tmp) / filename
        part.write_bytes(data)
        part.replace(archive)
    return archive


def unpack(archive, destination):
    prefix = archive.stem + "/"
    with tarfile.open(archive, "r:gz") as package:
        for member in package:
            if not member.isfile() or not member.name.startswith(prefix):
                raise ValueError(f"unexpected crate entry {member.name}")
            relative = member.name[len(prefix):]
            if "\\" in relative or ":" in relative or set(relative.split("/")) & {"", ".", ".."}:
                raise ValueError(f"invalid crate path {member.name}")
            output = destination / relative
            output.parent.mkdir(parents=True, exist_ok=True)
            with package.extractfile(member) as src, output.open("xb") as dst:
                shutil.copyfileobj(src, dst)


def prepare_source(name, spec, patch, cache, offline):
    destination = cache / "sources" / name
    stamp = destination / STAMP
    key = f"{name}-{spec['version']} {spec['sha256']} {digest(patch)}"
    if stamp.is_file() and stamp.read_bytes() == f"{key} {tree_digest(destination)}".encode():
        return

    archive = archive_for(name, spec, cache, offline)
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        source = Path(tmp) / "source"
        source.mkdir()
        unpack(archive, source)
        # Run outside the parent Git repository so Git cannot skip subdirectory paths.
        env = dict(os.environ, GIT_CEILING_DIRECTORIES=tmp)
        for var in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"):
            env.pop(var, None)
        result = subprocess.run(
            ["git", "-c", "core.autocrlf=false", "apply", "--whitespace=nowarn", "-"],
            input=patch, cwd=source, env=env, stderr=subprocess.PIPE,
        )
        if result.returncode:
            raise ValueError(result.stderr.decode(errors="replace").strip())
        manifest = tomllib.loads((source / "Cargo.toml").read_text(encoding="utf-8"))
        package = manifest["package"]
        if package["name"] != name or package["version"] != spec["version"]:
            raise ValueError(f"unexpected package identity for {name}")
        (source / STAMP).write_text(f"{key} {tree_digest(source)}", encoding="utf-8")

        # Publish only after the upstream package and the entire patch have passed.
        destination.parent.mkdir(exist_ok=True)
        previous = Path(tmp) / "previous"
        if destination.exists():
            destination.rename(previous)
        try:
            source.rename(destination)
        except OSError:
            if previous.exists():
                previous.rename(destination)
            raise
        print(f"Prepared {archive.stem}", file=sys.stderr)


def prepare(root, offline):
    vendor = root / "vendor"
    cache = root / "target/vendor"
    cache.mkdir(parents=True, exist_ok=True)
    with (cache / "prepare.lock").open("a+b") as lock:
        if os.name == "nt":
            import msvcrt
            import time

            # Downloads can exceed the ten-second wait built into LK_LOCK.
            while True:
                try:
                    msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except PermissionError:
                    time.sleep(0.2)
        else:
            import fcntl

            fcntl.flock(lock, fcntl.LOCK_EX)

        sources = tomllib.loads((vendor / "sources.toml").read_text(encoding="utf-8"))
        for name, spec in sources.items():
            for component in (name, spec["version"], spec["patch"]):
                if component in {"", ".", ".."} or Path(component).name != component:
                    raise SystemExit(f"Invalid vendor path component: {component!r}")
            patch = vendor / spec["patch"]
            try:
                prepare_source(name, spec, patch.read_bytes(), cache, offline)
            except (OSError, ValueError, tarfile.TarError) as error:
                raise SystemExit(f"Cannot prepare {name} with {patch.name}: {error}") from error


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    prepare(ROOT, args.offline or os.getenv("CARGO_NET_OFFLINE", "").lower() in {"true", "1"})
