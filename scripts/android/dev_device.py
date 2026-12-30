"""ADB operations for the explicitly selected Bamboo Launcher development shell."""

import hashlib
from pathlib import Path
import re
import shlex
import subprocess
import time

PACKAGE = "com.eurya0x13.bamboo.launcher"

_PRIVATE = """
set -eu
umask 077
test ! -L files
test ! -L files/bamboo-dev
mkdir -p files/bamboo-dev
cd files/bamboo-dev
chmod 700 .
"""

# Keep the write descriptor open across chmod. Android requires a read-only
# file before any executable content is written. Never modify a mapped inode.
_ATOMIC = """
tmp=
trap 'if [ -n "$tmp" ]; then rm -f "$tmp"; fi' EXIT
begin() {
    tmp=$(mktemp ./.upload-XXXXXXXX)
    exec 3>"$tmp"
    chmod 400 "$tmp"
}
commit() {
    exec 3>&-
    actual=$(sha256sum "$tmp")
    if [ "${actual%% *}" != "$1" ]; then
        echo 'Development upload SHA-256 mismatch' >&2
        exit 1
    fi
    test ! -d "$2"
    mv -f "$tmp" "$2"
    tmp=
}
begin
cat >&3
"""


def _digest(path: Path) -> str:
    checksum = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(chunk)
    return checksum.hexdigest()


def _check_digest(value: str) -> None:
    if not re.fullmatch("[a-f0-9]{64}", value):
        raise RuntimeError("Expected a lowercase SHA-256 digest")


class Device:
    def __init__(self, serial: str):
        if not serial.strip():
            raise RuntimeError("Select an Android device serial")
        self.serial = serial
        self._verified_shell = None

    def _adb(self, *args: str, data: Path | bytes = b"") -> str:
        command = ["adb", "-s", self.serial, *args]
        if isinstance(data, Path):
            with data.open("rb") as stream:
                result = subprocess.run(command, stdin=stream, capture_output=True)
        else:
            result = subprocess.run(command, input=data, capture_output=True)
        output = result.stdout.decode(errors="replace").strip()
        if result.returncode:
            error = result.stderr.decode(errors="replace").strip()
            raise RuntimeError(error or output or f"ADB exited with {result.returncode}")
        return output

    def _shell(self, *args: str, data: Path | bytes = b"") -> str:
        return self._adb("shell", "-T", shlex.join(args), data=data)

    def _private(self, script: str, data: Path | bytes = b"") -> str:
        return self._shell("run-as", PACKAGE, "sh", "-c", _PRIVATE + script, data=data)

    def _pid(self, suffix: str = "") -> str:
        # pidof exits 1 on no match. Transport and command errors must propagate.
        return self._shell("sh", "-c", f'pidof {PACKAGE}{suffix} || test "$?" = 1')

    def assert_idle(self) -> None:
        for suffix in (":game", ":terracotta"):
            if self._pid(suffix):
                raise RuntimeError(f"Stop {PACKAGE}{suffix} before deployment")
        services = self._shell("dumpsys", "activity", "services", f"{PACKAGE}/.DownloadService")
        if not services or "Permission Denial" in services or "Can't find service" in services:
            raise RuntimeError("Cannot check foreground downloads")
        if re.search(r"isForeground=true|foregroundId=[1-9]", services):
            raise RuntimeError("Wait for foreground downloads before deployment")

    def install(self, apk: Path) -> None:
        self.assert_idle()
        result = self._adb("install", "-r", str(apk.resolve(strict=True)))
        if "Success" not in result.splitlines():
            raise RuntimeError(result or "APK installation failed")

    def require_shell(self, apk: Path) -> None:
        paths = self._shell("pm", "path", PACKAGE).splitlines()
        if len(paths) != 1 or not paths[0].startswith("package:/") or not paths[0].endswith(
            "/base.apk"
        ):
            raise RuntimeError("Install the development shell APK first")
        path = paths[0].removeprefix("package:")
        # During --watch avoid hashing both large APKs again on every save. An install
        # changes the Android path or inode. Recheck both files after any change.
        remote_id = self._shell("stat", "-c", "%d:%i:%s:%Y:%Z", path)
        local = apk.stat()
        identity = (path, remote_id, local.st_dev, local.st_ino, local.st_size, local.st_ctime_ns)
        if remote_id and identity == self._verified_shell:
            return
        remote = self._shell("sha256sum", path).split()
        if not remote or remote[0] != _digest(apk):
            raise RuntimeError("Installed APK differs from the local development shell")
        uid = self._shell("run-as", PACKAGE, "id", "-u")
        if not uid.isdecimal() or int(uid) == 0:
            raise RuntimeError("Could not access the development shell's private files")
        self._verified_shell = identity

    def publish_library(self, path: Path, digest: str) -> None:
        _check_digest(digest)
        marker_hash = hashlib.sha256(f"{digest}\n".encode()).hexdigest()
        self._private(
            _ATOMIC
            + f"""
commit {digest} libbamboo_launcher-{digest}.so
begin
printf '%s\\n' {digest} >&3
commit {marker_hash} active
rm -f pending
""",
            path,
        )

    def publish_tokens(self, data: bytes) -> None:
        self._private(_ATOMIC + f"commit {hashlib.sha256(data).hexdigest()} tokens.toml", data)

    def clear_tokens(self) -> None:
        self._private("rm -f tokens.toml")

    def clear_library(self) -> None:
        self._private("rm -f active pending")

    def _loaded(self, pid: str, since: str) -> str | None:
        # Some devices omit all logcat records for the new PID. Inspect executable
        # mappings first. A marker on disk alone cannot prove which library ran.
        try:
            lines = self._shell(
                "run-as", PACKAGE, "grep", "-F", "libbamboo_launcher", f"/proc/{pid}/maps"
            )
        except RuntimeError:
            # On devices that deny access to maps, accept only a fresh process log.
            logs = self._shell(
                "logcat", "-d", "-v", "raw", f"--pid={pid}", "-T", since, "-s", "BambooDev:I"
            )
            for line in reversed(logs.splitlines()):
                if line.startswith("loaded "):
                    return line.removeprefix("loaded ")
            return None

        loaded = set()
        for line in lines.splitlines():
            fields = line.split(maxsplit=5)
            if len(fields) != 6 or "x" not in fields[1]:
                continue
            path = fields[-1]
            if path.endswith("/lib/arm64/libbamboo_launcher.so"):
                loaded.add("bundled")
            match = re.search(r"/files/bamboo-dev/libbamboo_launcher-([a-f0-9]{64})\.so$", path)
            if match:
                loaded.add(match[1])
        if len(loaded) > 1:
            raise RuntimeError("Multiple launcher libraries mapped in the new process")
        return next(iter(loaded), None)

    def restart(self, expected: str) -> None:
        if expected != "bundled":
            _check_digest(expected)
        self.assert_idle()
        previous = self._pid()
        self._shell("am", "force-stop", PACKAGE)
        since = self._shell("date", "+%m-%d %H:%M:%S.000")
        result = self._shell("am", "start", "-W", "-n", f"{PACKAGE}/.LauncherActivity")
        if "Error:" in result or "Status: timeout" in result:
            raise RuntimeError(result)

        deadline = time.monotonic() + 15
        pid = ""
        while time.monotonic() < deadline:
            current = self._pid()
            if pid and current != pid:
                raise RuntimeError("Launcher process exited during startup")
            if current.isdecimal() and current != previous:
                pid = current
                loaded = self._loaded(pid, since)
                if loaded:
                    if loaded != expected:
                        raise RuntimeError(f"Expected {expected}, launcher loaded {loaded}")
                    # DevApplication removes pending after a healthy startup.
                    pending = expected != "bundled" and self._private(
                        "if test -e pending; then echo yes; fi"
                    )
                    if not pending and self._pid() == pid:
                        return
            time.sleep(0.3)
        raise RuntimeError(f"Could not confirm BambooDev loaded {expected} in a new process")

    def prune(self, expected: str) -> None:
        """Called under the deployer's device lock, after successful startup."""
        if expected == "bundled":
            guard = "test ! -e active && test ! -L active || exit 0"
        else:
            _check_digest(expected)
            marker_hash = hashlib.sha256(f"{expected}\n".encode()).hexdigest()
            guard = f"""
    test -f active && test ! -L active || exit 0
    actual=$(sha256sum active)
    test "${{actual%% *}}" = {marker_hash} || exit 0"""
        self._private(
            f"""
for lib in libbamboo_launcher-*.so; do
    test -f "$lib" && test ! -L "$lib" || continue
    hash=${{lib#libbamboo_launcher-}}
    hash=${{hash%.so}}
    case "$hash" in *[!0-9a-f]*) continue ;; esac
    test "${{#hash}}" = 64 && test "$hash" != {expected} || continue
    test "$(stat -c %a "$lib")" = 400 || continue
    test ! -e pending && test ! -L pending || exit 0
    {guard}
    rm -f "$lib"
done
"""
        )
