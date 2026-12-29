#!/usr/bin/env python3
"""Build and deploy a local fast launcher without repackaging Android on every edit."""

import argparse
import fcntl
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import time
import tomllib
from zipfile import BadZipFile, ZipFile

sys.dont_write_bytecode = True

from dev_device import Device

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / "target"
VALIDATION = TARGET / "android-validation"
APK_NAME = "BambooLauncher-android-arm64-dev-shell.apk"


def arguments(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", default=os.environ.get("ANDROID_SERIAL"), help="ADB serial")
    actions = parser.add_subparsers(dest="action", required=True)
    for name, help_text in (
        ("install", "install the development APK once and restore bundled defaults"),
        ("update", "rebuild only the Rust library, sync it and restart the launcher"),
    ):
        command = actions.add_parser(name, help=help_text)
        command.add_argument("--no-build", action="store_true", help="use the last local artifact")
    tokens = actions.add_parser("tokens", help="preview a token TOML without a build or restart")
    tokens.add_argument("file", type=Path)
    tokens.add_argument("--watch", action="store_true", help="sync again after each save")
    actions.add_parser("reset-tokens", help="remove live token overrides without restarting")
    actions.add_parser("reset", help="restore bundled code and token defaults, then restart")
    args = parser.parse_args(argv)
    if not args.serial:
        parser.error("specify --serial or set ANDROID_SERIAL")
    return args


def build(mode: str) -> None:
    tmp = VALIDATION / "tmp"
    tmp.mkdir(exist_ok=True)
    env = os.environ.copy()
    env.update(CARGO_TARGET_DIR=str(TARGET), TMPDIR=str(tmp), PYTHONDONTWRITEBYTECODE="1")
    env.update(ZIG_LOCAL_CACHE_DIR=str(TARGET / "zig-local"))
    env.update(ZIG_GLOBAL_CACHE_DIR=str(TARGET / "zig-global"))
    subprocess.run(
        ["cargo", "build-platform", "android", mode, str(VALIDATION)],
        cwd=ROOT,
        env=env,
        check=True,
    )


def check_apk(apk: Path) -> None:
    if apk.is_symlink() or not apk.is_file():
        raise RuntimeError("Missing development APK. Run install first.")
    with ZipFile(apk) as archive:
        for lib in ("libbamboo_bootstrap.so", "libbamboo_launcher.so"):
            entry = "lib/arm64-v8a/" + lib
            if entry not in archive.namelist() or not archive.getinfo(entry).file_size:
                raise RuntimeError(f"Invalid development APK, missing {entry}")


def library_digest(path: Path) -> str:
    if path.is_symlink() or not path.is_file():
        raise RuntimeError("Missing launcher library. Run update without --no-build.")
    with path.open("rb") as stream:
        header = stream.read(20)
        # ELF64, little endian, ET_DYN, EM_AARCH64.
        if header[:6] != b"\x7fELF\x02\x01" or header[16:20] != b"\x03\0\xb7\0":
            raise RuntimeError("Expected an Android arm64 shared library")
        stream.seek(0)
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    symbols = subprocess.check_output(["readelf", "--dyn-syms", "--wide", path], text=True)
    if not any(
        line.endswith(" ANativeActivity_onCreate") and " GLOBAL " in line and " UND " not in line
        for line in symbols.splitlines()
    ):
        raise RuntimeError("Missing NativeActivity entry point")
    return digest


def read_tokens(path: Path) -> bytes:
    limit = 128 * 1024
    if not path.is_file():
        raise RuntimeError("Expected a local token file")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) > limit or not tomllib.loads(data.decode("utf-8")):
        raise RuntimeError("Expected a non-empty token TOML up to 128 KiB")
    return data


def watch_tokens(path: Path):
    """Coalesce saves and ignore incomplete edits, including editor rename windows."""
    last = read_tokens(path)
    yield last
    previous = last
    last_error = None
    while True:
        time.sleep(0.2)
        try:
            data = read_tokens(path)
        except (OSError, ValueError, RuntimeError) as error:
            previous = None
            if str(error) != last_error:
                last_error = str(error)
                print(f"Waiting for a valid file: {error}", file=sys.stderr)
            continue
        last_error = None
        if data == previous and data != last:
            last = data
            yield data
        previous = data


def deploy(args, device: Device, preview: bytes | None = None) -> None:
    apk = VALIDATION / "apk" / APK_NAME
    if args.action == "install":
        device.assert_idle()
        if not args.no_build:
            build("--dev-shell")
    check_apk(apk)
    if args.action == "install":
        device.install(apk)
    device.require_shell(apk)

    if args.action == "tokens":
        device.publish_tokens(preview if preview is not None else read_tokens(args.file))
        print("Token file synced. See BambooLauncher logs for validation and reload.", flush=True)
        return
    if args.action == "reset-tokens":
        device.clear_tokens()
        print("Token override removed.")
        return

    device.assert_idle()
    if args.action == "update":
        if not args.no_build:
            build("--launcher-only")
        library = VALIDATION / "dev-shell/libbamboo_launcher.so"
        expected = library_digest(library)
        device.publish_library(library, expected)
    else:
        device.clear_library()
        device.clear_tokens()
        expected = "bundled"
    device.restart(expected)
    device.prune(expected)
    print(f"Confirmed BambooDev loaded {expected}")


def main(argv=None) -> int:
    args = arguments(argv)
    try:
        if VALIDATION.resolve() != VALIDATION or not VALIDATION.is_dir():
            raise RuntimeError(f"Prepare {VALIDATION} with gpui-mobile and the validation key")
        device = Device(args.serial)
        watch = args.action == "tokens" and args.watch
        for preview in watch_tokens(args.file) if watch else (None,):
            # Leave the lock available for library updates between token edits.
            with (VALIDATION / "deploy.lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                deploy(args, device, preview)
    except KeyboardInterrupt:
        return 130
    except (OSError, ValueError, RuntimeError, BadZipFile, subprocess.CalledProcessError) as error:
        print(f"dev-shell failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
