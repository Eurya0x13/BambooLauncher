"""Capture one real BambooLauncher window or an authorized foreground Android activity."""

import argparse
import os
import re
import struct
import subprocess
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PACKAGE = "com.eurya0x13.bamboo.launcher"
ACTIVITY = re.compile(rf"\b{re.escape(PACKAGE)}/(?:{re.escape(PACKAGE)})?\.LauncherActivity\b")
NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,79}")
PNG = b"\x89PNG\r\n\x1a\n"


def validate_png(data):
    if not data.startswith(PNG):
        raise ValueError("screencap did not return PNG data")
    offset = len(PNG)
    width = height = 0
    pixels = False
    while offset + 12 <= len(data):
        length, tag = struct.unpack_from(">I4s", data, offset)
        end = offset + 8 + length
        if end + 4 > len(data):
            break
        checksum, = struct.unpack_from(">I", data, end)
        if zlib.crc32(data[offset + 4:end]) != checksum:
            raise ValueError("invalid PNG checksum")
        if offset == len(PNG):
            if tag != b"IHDR" or length != 13:
                raise ValueError("missing PNG header")
            width, height = struct.unpack_from(">II", data, offset + 8)
        elif tag == b"IDAT" and length:
            pixels = True
        elif tag == b"IEND" and not length and end + 4 == len(data):
            if width and height and pixels:
                return width, height
        offset = end + 4
    raise ValueError("truncated or empty PNG")


def require_launcher(state):
    for field in ("mCurrentFocus", "mFocusedApp"):
        windows = re.findall(rf"\b{field}=(.*)", state)
        active = [w for w in windows if w.strip() != "null"]
        if not active or not all(ACTIVITY.search(w) for w in active):
            raise ValueError("BambooLauncher must be the only focused application")
    if re.search(r"(?:ITYPE_STATUS_BAR|type=statusBars)\b.*?visible=true", state):
        raise ValueError("close the status bar before capturing")
    if re.search(r"(?:mShowingLockscreen|isStatusBarKeyguard)=true", state):
        raise ValueError("the phone is locked")


def android_frame(serial):
    if not serial or serial.startswith("emulator-"):
        raise ValueError("specify an authorized physical device")

    def adb(*args):
        return subprocess.check_output(["adb", "-s", serial, *args], timeout=30)

    def foreground():
        require_launcher(adb("shell", "dumpsys", "window").decode(errors="replace"))

    if adb("shell", "getprop", "ro.kernel.qemu").strip() == b"1":
        raise ValueError("an emulator is not a physical device")
    foreground()
    data = adb("exec-out", "screencap", "-p")
    foreground()
    return data


def desktop_frame(window):
    display = os.environ.get("DISPLAY")
    if not display or not 0 < window <= 0xFFFFFFFF:
        raise ValueError("specify the X11 window ID in the test display")

    def require_window():
        properties = subprocess.check_output(
            ["xprop", "-id", str(window), "WM_CLASS"], timeout=10
        )
        if b'"com.eurya0x13.BambooLauncher"' not in properties:
            raise ValueError("the requested X11 window does not belong to BambooLauncher")

    require_window()
    data = subprocess.check_output([
        "ffmpeg", "-nostdin", "-v", "error", "-f", "x11grab", "-window_id", str(window),
        "-draw_mouse", "0", "-i", display, "-frames:v", "1", "-f", "image2pipe",
        "-vcodec", "png", "pipe:1",
    ], timeout=30)
    require_window()
    return data


def capture(platform, name, target, *, root=ROOT):
    readers = {"desktop": desktop_frame, "android": android_frame}
    if platform not in readers or not NAME.fullmatch(name):
        raise ValueError("use a supported platform and a simple screenshot name")
    folder = root / "target/ui-review" / platform
    for directory in (folder.parent.parent, folder.parent, folder):
        if directory.is_symlink():
            raise ValueError("symlinks are not allowed in the output directory")
    output = folder / f"{name}.png"
    if output.exists():
        raise ValueError("screenshot already exists, use a different name")

    data = readers[platform](target)
    width, height = validate_png(data)
    folder.mkdir(parents=True, exist_ok=True)
    with output.open("xb") as image:
        image.write(data)
    return output, width, height


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--serial", help="authorized physical device serial or host:port")
    source.add_argument("--window", type=lambda n: int(n, 0), help="X11 launcher ID, decimal or hex")
    parser.add_argument("--name", required=True, help="unique label, e.g. instance-tools-light")
    args = parser.parse_args()
    try:
        if args.serial is not None:
            path, width, height = capture("android", args.name, args.serial)
        else:
            path, width, height = capture("desktop", args.name, args.window)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    print(f"{width}x{height} {path}")


if __name__ == "__main__":
    main()
