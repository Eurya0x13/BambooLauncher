#!/usr/bin/env python3
"""BambooLauncher Android one-click debug bundle collector.

Single-file, zero-dependency Python 3.8+ script (Windows / macOS / Linux).
Collects device & CPU topology, GPU/SurfaceFlinger/display state, thread
affinity + schedstat (with optional delta sampling), filtered logcat, and
game/renderer log files into one shareable ZIP archive.

Usage:
  # Snapshot while the game is already running (default):
  python collect-debug.py

  # Live-watch logcat BEFORE launching the game (best for startup/FPS/crash issues):
  python collect-debug.py --watch

  # Specify device serial or output zip:
  python collect-debug.py -s 192.168.1.12:39907 -o my-debug.zip
"""

from __future__ import annotations

import argparse
from collections import deque
import datetime as dt
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
from pathlib import Path
from typing import NamedTuple, Dict, List, Optional, Tuple

DEFAULT_PACKAGE = "com.eurya0x13.bamboo.launcher"
MAX_PULLED_LOG_BYTES = 8 * 1024 * 1024  # 8 MiB per pulled log file

SENSITIVE_PATTERNS = [
    (re.compile(
        r"""(?ix)(\b(?:access[_-]?token|refresh[_-]?token|id[_-]?token|client[_-]?token|"""
        r"""password|client_secret|session[_-]?id|authorization|cookie|token)\b["']?"""
        r"""(?:[ \t]*[:=][ \t]*|[ \t]+)(?:(?:Bearer|Basic)[ \t]+)?)"""
        r"""(?:"[^"\r\n]*"|'[^'\r\n]*'|[^\s&,;}\]]+)"""
    ), r"\1<REDACTED>"),
    (re.compile(r"(?i)(\bBearer\s+)\S+"), r"\1<REDACTED>"),
]

ALOOPER_SPAM_MARKER = "Spurious ALOOPER_POLL_CALLBACK from ALooper_pollOnce()"

LOGCAT_WATCH_FILTERS = [
    "BambooGame:V",
    "BambooVulkan:V",
    "BambooLauncher:I",
    "Swappy:I",
    "SwappyGL:I",
    "SwappyVk:I",
    "MobileGL:I",
]
CRASH_FILTERS = [
    "AndroidRuntime:E",
    "DEBUG:I",
    "libc:F",
    "ActivityManager:W",
]


def print_status(msg: str) -> None:
    print(f"[bamboo-debug] {msg}", flush=True)


def redact_text(text: str) -> str:
    for pattern, repl in SENSITIVE_PATTERNS:
        text = pattern.sub(repl, text)
    return text


def dedup_alooper_spam(text: str) -> Tuple[str, int]:
    """Collapse repeated ALOOPER_POLL_CALLBACK spam lines from older APKs."""
    out: List[str] = []
    suppressed = 0
    seen_once = False

    for line in text.splitlines(keepends=True):
        if ALOOPER_SPAM_MARKER in line:
            if not seen_once:
                out.append(line)
                seen_once = True
            else:
                suppressed += 1
        else:
            out.append(line)

    if suppressed:
        out.append(
            f"\n[bamboo-debug] (suppressed {suppressed} repeated ALOOPER_POLL_CALLBACK lines)\n"
        )

    return "".join(out), suppressed


def find_adb(explicit: Optional[str]) -> str:
    if explicit:
        if Path(explicit).is_file():
            return explicit

        found = shutil.which(explicit)
        if found:
            return found

        raise SystemExit(f"Error: adb not found at '{explicit}'")

    found = shutil.which("adb")
    if found:
        return found

    exe = "adb.exe" if os.name == "nt" else "adb"
    candidates: List[Path] = []

    for env_var in ("ANDROID_SDK_ROOT", "ANDROID_HOME"):
        val = os.environ.get(env_var)
        if val:
            candidates.append(Path(val) / "platform-tools" / exe)

    if os.name == "nt":
        local_app = os.environ.get("LOCALAPPDATA")
        if local_app:
            candidates.append(Path(local_app) / "Android" / "Sdk" / "platform-tools" / exe)

        user_profile = os.environ.get("USERPROFILE")
        if user_profile:
            candidates.append(Path(user_profile) / "platform-tools" / exe)
    else:
        home = Path.home()
        candidates.extend(
            [
                home / "Android" / "Sdk" / "platform-tools" / exe,
                home / "Library" / "Android" / "sdk" / "platform-tools" / exe,
            ]
        )

    for candidate in candidates:
        if candidate.is_file():
            return str(candidate)

    raise SystemExit(
        "Error: could not find 'adb'. Please install Android platform-tools and add it to PATH, "
        "or pass --adb /path/to/adb."
    )


class AdbClient:
    def __init__(self, adb_bin: str, serial: Optional[str] = None) -> None:
        self.adb_bin = adb_bin
        self.serial = serial

    def _base_cmd(self) -> List[str]:
        cmd = [self.adb_bin]
        if self.serial:
            cmd.extend(["-s", self.serial])
        return cmd

    def run(
        self,
        args: List[str],
        *,
        timeout: float = 20.0,
        check: bool = False,
    ) -> subprocess.CompletedProcess[str]:
        cmd = self._base_cmd() + args
        try:
            proc = subprocess.run(
                cmd,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=timeout,
            )
        except subprocess.TimeoutExpired as exc:
            stdout = (exc.stdout.decode("utf-8", "replace") if isinstance(exc.stdout, bytes)
                      else (exc.stdout or ""))
            stderr = (exc.stderr.decode("utf-8", "replace") if isinstance(exc.stderr, bytes)
                      else (exc.stderr or ""))

            return subprocess.CompletedProcess(
                cmd, 124, stdout, stderr + f"\n[timeout after {timeout}s]")

        if check and proc.returncode != 0:
            raise RuntimeError(
                f"Command failed ({proc.returncode}): {' '.join(cmd)}\n{proc.stderr}")

        return proc

    def shell(self, script: str, *, timeout: float = 20.0) -> str:
        proc = self.run(["shell", script], timeout=timeout)
        out = proc.stdout.replace("\r\n", "\n")

        if proc.stderr.strip():
            err = proc.stderr.replace("\r\n", "\n").strip()
            if out and not out.endswith("\n"):
                out += "\n"
            out += f"[adb stderr] {err}\n"

        return out

    def pull_bytes(self, remote_path: str,
                   max_bytes: int = MAX_PULLED_LOG_BYTES) -> Tuple[Optional[bytes], str]:
        with tempfile.TemporaryDirectory(prefix="bamboo_pull_") as tmp:
            local = Path(tmp) / "file"
            proc = self.run(["pull", remote_path, str(local)], timeout=30.0)

            if proc.returncode != 0 or not local.is_file():
                return None, (proc.stderr or proc.stdout or f"exit {proc.returncode}").strip()

            size = local.stat().st_size
            if size <= max_bytes:
                return local.read_bytes(), f"ok ({size} bytes)"

            # Keep head + tail if oversized so both startup header and recent tail are preserved.
            head_len = max_bytes // 4
            tail_len = max_bytes - head_len

            with local.open("rb") as f:
                head = f.read(head_len)
                f.seek(size - tail_len)
                tail = f.read(tail_len)

            note = (f"\n\n... [truncated {size - max_bytes} bytes in "
                    f"middle; original={size} bytes] ...\n\n").encode("utf-8")

            return head + note + tail, f"truncated ({size} -> {max_bytes} bytes)"


def select_device(adb_bin: str, requested_serial: Optional[str]) -> str:
    client = AdbClient(adb_bin)
    proc = client.run(["devices", "-l"], timeout=10.0)

    if proc.returncode != 0:
        raise SystemExit(f"Error running 'adb devices': {proc.stderr.strip()}")

    devices: List[Tuple[str, str, str]] = []
    for line in proc.stdout.splitlines()[1:]:
        line = line.strip()
        if not line:
            continue

        parts = line.split()
        if len(parts) < 2:
            continue

        serial, state = parts[0], parts[1]
        desc = " ".join(parts[2:])
        devices.append((serial, state, desc))

    if requested_serial:
        for serial, state, _ in devices:
            if serial == requested_serial:
                if state != "device":
                    raise SystemExit(
                        f"Error: device '{serial}' is in state '{state}'. "
                        "Please unlock phone and accept USB/Wireless debugging prompt."
                    )

                return serial

        raise SystemExit(
            f"Error: requested device '{requested_serial}' not found in 'adb devices'.")

    ready = [d for d in devices if d[1] == "device"]
    if not ready:
        if devices:
            states = ", ".join(f"{s} ({st})" for s, st, _ in devices)
            raise SystemExit(
                f"Error: no authorized online device found ({states}). "
                "Check USB debugging authorization on the phone."
            )

        raise SystemExit(
            "Error: no Android device connected via adb. "
            "Connect USB or run 'adb connect <ip:port>' first."
        )

    if len(ready) == 1:
        return ready[0][0]

    print("Multiple Android devices detected:")

    for idx, (serial, _, desc) in enumerate(ready, start=1):
        print(f"  [{idx}] {serial}  {desc}")

    while True:
        try:
            choice = input(f"Select device [1-{len(ready)}]: ").strip()
        except EOFError:
            return ready[0][0]

        if choice.isdigit() and 1 <= int(choice) <= len(ready):
            return ready[int(choice) - 1][0]

        print("Invalid selection, try again.")


def collect_device_props(adb: AdbClient, package: str) -> Tuple[Dict[str, str], str]:
    props_cmd = r"""
for k in \
  ro.product.manufacturer \
  ro.product.brand \
  ro.product.model \
  ro.product.device \
  ro.soc.manufacturer \
  ro.soc.model \
  ro.board.platform \
  ro.hardware \
  ro.hardware.egl \
  ro.hardware.vulkan \
  ro.opengles.version \
  ro.product.cpu.abi \
  ro.build.version.release \
  ro.build.version.sdk \
  ro.build.display.id \
  ro.miui.ui.version.name \
  ro.build.fingerprint
do
  v=$(getprop "$k" 2>/dev/null)
  printf '%s=%s\n' "$k" "$v"
done
echo "=== UNAME ==="
uname -a 2>/dev/null || true
echo "=== PACKAGE ==="
dumpsys package """ + package + r""" 2>/dev/null \
  | grep -E -e 'versionCode|versionName|firstInstallTime|lastUpdateTime' \
            -e 'codePath|legacyNativeLibraryDir|pkgFlags|flags=\[' | head -n 25
"""
    raw = adb.shell(props_cmd, timeout=15.0)
    props: Dict[str, str] = {}

    for line in raw.splitlines():
        if line.startswith("==="):
            break
        if "=" in line:
            k, v = line.split("=", 1)
            props[k.strip()] = v.strip()

    return props, raw


def collect_cpu_topology(adb: AdbClient) -> str:
    script = r"""
for c in /sys/devices/system/cpu/cpu[0-9]*; do
  name=${c##*/}
  max=$(cat "$c/cpufreq/cpuinfo_max_freq" 2>/dev/null || echo "?")
  min=$(cat "$c/cpufreq/cpuinfo_min_freq" 2>/dev/null || echo "?")
  cur=$(cat "$c/cpufreq/scaling_cur_freq" 2>/dev/null || echo "?")
  cap=$(cat "$c/cpu_capacity" 2>/dev/null || echo "?")
  gov=$(cat "$c/cpufreq/scaling_governor" 2>/dev/null || echo "?")
  printf '%s max_khz=%s min_khz=%s cur_khz=%s capacity=%s gov=%s\n' \
    "$name" "$max" "$min" "$cur" "$cap" "$gov"
done
echo "=== MEMORY ==="
head -n 8 /proc/meminfo 2>/dev/null || true
"""
    return adb.shell(script, timeout=15.0)


def collect_gpu_and_display(adb: AdbClient, package: str) -> str:
    script = rf"""
echo "=== SURFACEFLINGER GLES / VULKAN / REFRESH ==="
dumpsys SurfaceFlinger 2>/dev/null \
  | grep -iE -e 'GLES:|Vulkan|Adreno|Mali|PowerVR|Xclipse|refresh|fps|activeMode' \
            -e 'DisplayMode|FrameRate|vote|bamboo|SurfaceView' | head -n 160
echo "=== SURFACEFLINGER DISPLAYS ==="
dumpsys SurfaceFlinger --displays 2>/dev/null | head -n 80
echo "=== DUMPSYS GPU ==="
dumpsys gpu 2>/dev/null | head -n 100
echo "=== DUMPSYS DISPLAY (MODES / REFRESH) ==="
dumpsys display 2>/dev/null \
  | grep -iE -e 'mActiveDisplayMode|DisplayModeRecord|renderFrameRate|refreshRate' \
            -e 'supportedModes|DisplayInfo|mCurrentRefreshRate' | head -n 60
echo "=== GFXINFO ({package}) ==="
dumpsys gfxinfo {package} 2>/dev/null | head -n 50
"""
    return adb.shell(script, timeout=25.0)


def find_pids(adb: AdbClient, package: str) -> Dict[str, Optional[int]]:
    script = rf"""
game_pid=$(pidof {package}:game 2>/dev/null | awk '{{print $1}}')
main_pid=$(pidof {package} 2>/dev/null | awk '{{print $1}}')
printf 'game=%s\nmain=%s\n' "$game_pid" "$main_pid"
"""
    out = adb.shell(script, timeout=10.0)
    result: Dict[str, Optional[int]] = {"game": None, "main": None}

    for line in out.splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            k = k.strip()
            v = v.strip()
            if k in result and v.isdigit():
                result[k] = int(v)

    return result


class ThreadSample(NamedTuple):
    start: int
    uptime: float
    nice: int
    cpus: str
    name: str
    counters: Optional[Tuple[int, int, int]]


def capture_threads_once(adb: AdbClient, pid: int) -> Tuple[str, Dict[int, ThreadSample]]:
    # Shell builtins avoid spawning several processes per thread. Strip through
    # the final ')' in comm before indexing stat fields 19 (nice) and 22 (start).
    script = r"""
sample() {
  IFS= read -r stat < "$1/stat" || return
  dir=$1
  set -- ${stat##*) }
  [ "$#" -ge 20 ] || return
  nice=${17}
  start=${20}
  cpus=?; voluntary=?; involuntary=?
  while read -r key value rest; do
    case "$key" in
      Cpus_allowed_list:) cpus=$value ;;
      voluntary_ctxt_switches:) voluntary=$value ;;
      nonvoluntary_ctxt_switches:) involuntary=$value ;;
    esac
  done < "$dir/status"
  read -r uptime rest < /proc/uptime || return
  IFS= read -r ss < "$dir/schedstat" || ss=?
  IFS= read -r name < "$dir/comm" || return
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "${dir##*/}" "$start" "$uptime" "$nice" "$cpus" "$ss" "$voluntary" "$involuntary" "$name"
}
for t in /proc/%PID%/task/*; do
  [ -d "$t" ] || continue
  sample "$t" 2>/dev/null
done
""".replace("%PID%", str(pid))
    raw = adb.shell(script, timeout=20.0)
    parsed: Dict[int, ThreadSample] = {}

    for line in raw.splitlines():
        fields = line.split("\t", 8)
        if len(fields) != 9:
            continue

        tid, start, uptime, nice, cpus, ss, _, _, name = fields
        try:
            counters = None
            parts = ss.split()

            if len(parts) == 3 and all(part.isdigit() for part in parts):
                counters = (int(parts[0]), int(parts[1]), int(parts[2]))

            parsed[int(tid)] = ThreadSample(
                int(start), float(uptime), int(nice), cpus, name, counters)
        except ValueError:
            continue

    header = "TID\tSTART_TICKS\tUPTIME_S\tNI\tCPUS\tSCHEDSTAT\tVCTX\tNVCTX\tCOMM\n"

    return header + raw, parsed


def format_thread_delta(first: Dict[int, ThreadSample], second: Dict[int, ThreadSample]) -> str:
    rows = []
    skipped = 0

    for tid, sample in second.items():
        old = first.get(tid)
        if (old is None or old.start != sample.start or old.counters is None or
                sample.counters is None or sample.uptime <= old.uptime):
            skipped += 1
            continue

        dr, dw, ds = (end - begin for begin, end in zip(old.counters, sample.counters))
        if min(dr, dw, ds) < 0:
            skipped += 1
            continue

        rows.append((dr / 1e6, dw / 1e6, ds, tid, sample.nice, sample.cpus,
                     sample.name, sample.uptime - old.uptime))

    rows.sort(key=lambda item: (item[0] + item[1]), reverse=True)
    lines = [
        f"=== THREAD SCHEDSTAT DELTA (skipped={skipped}, sorted by run+wait ms) ===",
        f"{'TID':>7} {'NI':>4} {'CPUS':<8} {'RUN_MS':>9} {'WAIT_MS':>9} {'SLICES':>8} "
        f"WINDOW_S COMM",
    ]

    for dr, dw, ds, tid, ni, cpus, comm, window in rows:
        if dr < 0.05 and dw < 0.05 and ds == 0:
            continue
        lines.append(
            f"{tid:>7} {ni:>4} {cpus:<8} {dr:>9.2f} {dw:>9.2f} {ds:>8} {window:>8.2f} {comm}")

    return "\n".join(lines) + "\n"


def try_collect_maps(adb: AdbClient, package: str, pid: int) -> str:
    # SELinux can reject the actual read even when the shell's -r test succeeds.
    for label, prefix in (("DIRECT", []), ("RUN-AS", ["run-as", package])):
        result = adb.run(["shell", *prefix, "cat", f"/proc/{pid}/maps"], timeout=15.0)
        if result.returncode:
            continue

        libraries = set()
        for line in result.stdout.splitlines():
            parts = line.split(None, 5)
            if len(parts) == 6 and parts[5].startswith("/"):
                name = parts[5].rsplit("/", 1)[-1]
                if ".so" in name:
                    libraries.add(name)

        if libraries:
            return (f"=== {label} mapped libraries (PID={pid}) ===\n" +
                    "\n".join(sorted(libraries)) + "\n")

    return f"Maps unavailable for PID={pid}. See game-logs/runtime-env.txt for the game process.\n"


def collect_logcat_dump(adb: AdbClient, pids: Dict[str, Optional[int]],
                        include_private: bool = False) -> Tuple[str, str]:
    # 1) Targeted Bamboo + crash logcat
    args = ["logcat", "-d", "-v", "threadtime", "-s", *LOGCAT_WATCH_FILTERS,
            *(CRASH_FILTERS if include_private else []), "*:S"]
    proc = adb.run(args, timeout=20.0)
    bamboo_log, suppressed = dedup_alooper_spam(proc.stdout.replace("\r\n", "\n"))

    if proc.stderr.strip():
        bamboo_log += f"\n[adb stderr] {proc.stderr.strip()}\n"

    if not include_private:
        return redact_text(bamboo_log), ""

    # 2) Per-PID dump for :game (captures driver/Mesa/Vulkan/JVM lines with any tag!)
    pid_sections: List[str] = []
    for label, pid in pids.items():
        if not pid:
            continue

        p = adb.run(["logcat", "-d", "-v", "threadtime", f"--pid={pid}"], timeout=20.0)
        body, sp = dedup_alooper_spam(p.stdout.replace("\r\n", "\n"))
        lines = body.splitlines()

        if len(lines) > 4000:
            body = "\n".join(lines[:500] + [f"... ({len(lines) - 4000} lines omitted) ..."] +
                             lines[-3500:]) + "\n"

        pid_sections.append(f"=== LOGCAT --pid={pid} ({label}, lines={len(lines)}, "
                            f"suppressed_spam={sp}) ===\n{body}")

    return redact_text(bamboo_log), redact_text("\n".join(pid_sections))


def discover_and_pull_game_logs(
    adb: AdbClient, package: str, include_private: bool = False) -> Tuple[Dict[str, bytes], str]:
    base = f"/sdcard/Android/data/{package}/files"
    script = rf"""
base="{base}"
if [ ! -d "$base" ]; then
  echo "MISSING:$base"
  exit 0
fi
find "$base" -maxdepth 5 -type f \( \
  -name 'runtime-env.txt' -o \
  -name 'mobilegl.log' -o \
  -name 'room.log' -o \
  -name 'latest.log' -o \
  -name 'latest-launch.log' -o \
  -name 'java-output.log' -o \
  -name 'glibc-worker.log' -o \
  -name '.bamboo-gc-*.log' -o \
  -name 'crash-*.txt' -o \
  -name 'hs_err_pid*.log' \
\) 2>/dev/null | while IFS= read -r f; do
  ts=$(stat -c '%Y' "$f" 2>/dev/null || echo 0)
  sz=$(stat -c '%s' "$f" 2>/dev/null || echo 0)
  printf '%s\t%s\t%s\n' "$ts" "$sz" "$f"
done | sort -rn | head -n 20
"""

    if not include_private:
        script = rf"""
base="{base}"
for f in "$base/runtime-env.txt" "$base/mobilegl.log"; do
  [ -f "$f" ] && printf '0\t0\t%s\n' "$f"
done
"""

    raw = adb.shell(script, timeout=20.0)
    pulled: Dict[str, bytes] = {}
    notes: List[str] = []

    if raw.strip().startswith("MISSING:"):
        notes.append(f"External files dir not accessible or missing: {base}")
        return pulled, "\n".join(notes) + "\n"

    candidates: List[Tuple[int, int, str]] = []
    for line in raw.splitlines():
        parts = line.split("\t")
        if len(parts) == 3 and parts[2].startswith(base + "/"):
            relative = parts[2][len(base) + 1:]
            if ".." in relative.split("/") or "\\" in relative or relative.startswith("/"):
                continue

            if not include_private and relative not in ("runtime-env.txt", "mobilegl.log"):
                continue

            try:
                ts, sz = int(parts[0]), int(parts[1])
            except ValueError:
                ts, sz = 0, 0

            candidates.append((ts, sz, parts[2]))

    if not candidates:
        notes.append(f"No matching log files found under {base}")
        return pulled, "\n".join(notes) + "\n"

    # Prioritize runtime-env.txt first, then up to 12 most recent logs
    candidates.sort(key=lambda item: (item[2].endswith("/runtime-env.txt"), item[0]), reverse=True)

    for ts, sz, remote in candidates[:13]:
        rel = remote[len(base) + 1:]
        data, status = adb.pull_bytes(remote)

        if data is not None:
            text = redact_text(data.decode("utf-8", errors="replace"))
            pulled[f"game-logs/{rel}"] = text.encode("utf-8")
            notes.append(f"PULLED  {rel}  ({status})")
        else:
            notes.append(f"FAILED  {rel}  ({status})")

    return pulled, "\n".join(notes) + "\n"


class LiveLogcatRecorder:
    """Streams filtered logcat in a background thread so ring-buffer spam cannot evict logs."""

    def __init__(self, adb: AdbClient) -> None:
        self.adb = adb
        self._proc: Optional[subprocess.Popen[str]] = None
        self._thread: Optional[threading.Thread] = None
        self._lines = deque(maxlen=20000)
        self._suppressed = 0
        self._seen_alooper = False
        self._stop = threading.Event()

    def start(self, include_private: bool = False) -> None:
        # Use device time and retain the existing ring buffer for crash diagnosis.
        stamp = self.adb.shell("date '+%m-%d %H:%M:%S.000'").strip()
        if not re.fullmatch(r"\d\d-\d\d \d\d:\d\d:\d\d\.000", stamp):
            stamp = "1"

        cmd = self.adb._base_cmd() + [
            "logcat", "-T", stamp, "-v", "threadtime", "-s", *LOGCAT_WATCH_FILTERS,
            *(CRASH_FILTERS if include_private else []), "*:S"]
        self._proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self._thread = threading.Thread(target=self._reader, daemon=True)

        self._thread.start()

    def _reader(self) -> None:
        assert self._proc is not None and self._proc.stdout is not None

        for line in self._proc.stdout:
            if self._stop.is_set():
                break

            if ALOOPER_SPAM_MARKER in line:
                if not self._seen_alooper:
                    self._seen_alooper = True
                    self._lines.append(line)
                else:
                    self._suppressed += 1

                continue

            self._lines.append(line)

    def stop(self) -> str:
        self._stop.set()

        if self._proc is not None:
            try:
                self._proc.terminate()
                self._proc.wait(timeout=3.0)
            except Exception:
                try:
                    self._proc.kill()
                except Exception:
                    pass

        if self._thread is not None:
            self._thread.join(timeout=2.0)

        text = "".join(self._lines)
        if self._suppressed:
            text += (f"\n[bamboo-debug] (suppressed {self._suppressed} "
                     f"repeated ALOOPER_POLL_CALLBACK lines)\n")

        return redact_text(text)


def build_summary(
    *,
    package: str,
    props: Dict[str, str],
    pids: Dict[str, Optional[int]],
    gpu_display: str,
    game_threads: Optional[Dict[int, ThreadSample]],
    bamboo_log: str,
    live_log: Optional[str],
    runtime_env_txt: Optional[str],
    log_pull_notes: str,
    files_in_zip: List[str],
) -> str:
    lines: List[str] = []
    lines.append("============================================================")
    lines.append(" BambooLauncher Android Debug Bundle Summary")
    lines.append("============================================================")
    lines.append(f"Captured at : {dt.datetime.now().astimezone().isoformat(timespec='seconds')}")
    lines.append(f"Package     : {package}")
    lines.append(
        f"Device      : {props.get('ro.product.manufacturer', '?')} "
        f"{props.get('ro.product.model', '?')} "
        f"(SoC={props.get('ro.soc.model') or props.get('ro.board.platform') or '?'}, "
        f"hw={props.get('ro.hardware', '?')})"
    )
    lines.append(
        f"Android     : {props.get('ro.build.version.release', '?')} "
        f"(API {props.get('ro.build.version.sdk', '?')}, "
        f"ABI={props.get('ro.product.cpu.abi', '?')})"
    )
    lines.append(
        f"Graphics    : egl={props.get('ro.hardware.egl', '?')}, "
        f"vulkan={props.get('ro.hardware.vulkan', '?')}, "
        f"opengles={props.get('ro.opengles.version', '?')}"
    )
    lines.append(f"PIDs        : game={pids.get('game') or 'NOT RUNNING'}, "
                 f"main={pids.get('main') or 'NOT RUNNING'}")
    lines.append("")

    # SurfaceFlinger GLES highlight
    gles_lines = [l.strip() for l in gpu_display.splitlines() if "GLES:" in l or "Vulkan" in l][:4]
    if gles_lines:
        lines.append("=== GPU / SURFACEFLINGER HIGHLIGHTS ===")
        lines.extend(gles_lines)
        lines.append("")

    if runtime_env_txt:
        lines.append("=== GAME RUNTIME ENV (game-logs/runtime-env.txt) ===")
        lines.extend(runtime_env_txt.strip().splitlines()[:45])
        lines.append("")

    # Thread highlights
    if game_threads is not None:
        lines.append(f"=== GAME THREAD HIGHLIGHTS (total={len(game_threads)}) ===")
        sched_threads = [
            (tid, sample.nice, sample.cpus, sample.name)
            for tid, sample in sorted(game_threads.items())
            if sample.name in ("BambooSched", "Render thread", "Server thread", "Sound engine")
            or sample.name.startswith(
                ("Worker-Main", "C1 ", "C2 ", "G1 ", "IO-Worker", "Netty", "mali", "adreno", "zfq",
                 "gdrv"))]

        for tid, ni, cpus, comm in sched_threads[:40]:
            lines.append(f"  tid={tid:<6} ni={ni:<4} cpus={cpus:<7} {comm}")

        lines.append("")

    # Key log lines (renderer, scheduler, present FPS, crashes)
    combined_log = (live_log or "") + "\n" + bamboo_log
    key_re = re.compile(
        r"BambooSched|Thread scheduler|BAMBOO_FRAME_RATES|present|"
        r"Swappy|ADPF|Vulkan|Zink|MobileGL|GL_RENDERER|OpenGL|"
        r"refresh|FPS|FATAL|AndroidRuntime|SIGSEGV|SIGABRT|ANR|Exception",
        re.IGNORECASE,
    )
    highlights = [l for l in combined_log.splitlines() if key_re.search(l)]

    if highlights:
        lines.append(
            f"=== LOG HIGHLIGHTS (showing up to 50 of {len(highlights)} matching lines) ===")
        lines.extend(highlights[-50:])
        lines.append("")

    lines.append("=== PULLED GAME LOGS ===")
    lines.append(log_pull_notes.strip())
    lines.append("")

    lines.append("=== BUNDLE CONTENTS ===")

    for name in sorted(files_in_zip):
        lines.append(f"  - {name}")

    lines.append("")

    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Collect BambooLauncher Android debug logs, "
                    "GPU/display info, and thread scheduling snapshots."
    )
    parser.add_argument("-s", "--serial",
                        help="ADB device serial (auto-selected if only one device is online).")
    parser.add_argument("--adb", help="Explicit path to adb executable.")
    parser.add_argument("-p", "--package", default=DEFAULT_PACKAGE,
                        help=f"Android package name (default: {DEFAULT_PACKAGE}).")
    parser.add_argument(
        "--watch",
        action="store_true",
        help="Start live-recording logcat BEFORE launching the game, "
             "then press Enter once in-game or after reproducing the bug.",
    )
    parser.add_argument("--no-clear", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--include-private-logs", action="store_true",
                        help="Include game, chat, room and crash logs. Review before sharing.")
    parser.add_argument(
        "--interval",
        type=float,
        default=2.0,
        help="Seconds between two thread schedstat samples for "
             "CPU/wait delta (0 to skip second sample; default: 2.0).",
    )
    parser.add_argument("--no-logs", action="store_true",
                        help="Skip pulling log files from /sdcard/Android/data/<package>/files.")
    parser.add_argument(
        "-o", "--output",
        help="Output ZIP file path (default: ./bamboo-debug-<model>-<timestamp>.zip).")
    args = parser.parse_args()

    if not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z][A-Za-z0-9_]*)+", args.package):
        parser.error("Invalid Android package name")

    adb_bin = find_adb(args.adb)
    serial = select_device(adb_bin, args.serial)
    adb = AdbClient(adb_bin, serial)

    print_status(f"Connected to device: {serial}")

    live_log: Optional[str] = None
    if args.watch:
        recorder = LiveLogcatRecorder(adb)
        print_status(
            "Starting live logcat recorder (filtered to BambooGame / BambooVulkan / Swappy)...")
        recorder.start(args.include_private_logs)
        print()
        print("  >>> Now launch BambooLauncher / enter the game and reproduce the issue.")
        print("  >>> When ready (keep the game open if possible), "
              "press ENTER to capture snapshot & finish.")
        print("  >>> (Or press Ctrl+C to stop and save immediately.)")
        print()

        try:
            input()
        except (KeyboardInterrupt, EOFError):
            print()

        print_status("Stopping live logcat recorder...")
        live_log = recorder.stop()

    print_status("Collecting device properties & package info...")
    props, device_txt = collect_device_props(adb, args.package)

    print_status("Collecting CPU topology & memory info...")
    cpu_txt = collect_cpu_topology(adb)

    print_status("Collecting GPU, SurfaceFlinger & display refresh-rate info...")
    gpu_txt = collect_gpu_and_display(adb, args.package)

    pids = find_pids(adb, args.package)
    print_status(f"Detected processes: game={pids['game'] or 'not running'}, "
                 f"main={pids['main'] or 'not running'}")

    bundle: Dict[str, bytes] = {
        "device-info.txt": device_txt.encode("utf-8"),
        "cpu-topology.txt": cpu_txt.encode("utf-8"),
        "gpu-display.txt": gpu_txt.encode("utf-8"),
    }

    game_threads_latest: Optional[Dict[int, ThreadSample]] = None

    for role in ("game", "main"):
        pid = pids.get(role)
        if not pid:
            continue

        print_status(f"Capturing {role} process (PID={pid}) threads, affinity & schedstat...")
        raw1, parsed1 = capture_threads_once(adb, pid)
        content = raw1
        latest = parsed1

        if role == "game" and args.interval > 0:
            print_status(
                f"Waiting {args.interval:.1f}s for second schedstat sample (CPU/wait delta)...")
            time.sleep(args.interval)
            raw2, parsed2 = capture_threads_once(adb, pid)
            delta_txt = format_thread_delta(parsed1, parsed2)
            content = delta_txt + "\n=== FIRST ===\n" + raw1 + "\n=== SECOND ===\n" + raw2
            latest = parsed2

        if role == "game":
            game_threads_latest = latest

        bundle[f"threads-{role}.txt"] = content.encode("utf-8")
        bundle[f"maps-{role}.txt"] = try_collect_maps(adb, args.package, pid).encode("utf-8")

    print_status("Dumping logcat...")
    bamboo_log, pid_log = collect_logcat_dump(adb, pids, args.include_private_logs)
    bundle["logcat-bamboo.txt"] = bamboo_log.encode("utf-8")

    if pid_log.strip():
        bundle["logcat-pids.txt"] = pid_log.encode("utf-8")

    if live_log is not None:
        bundle["logcat-live.txt"] = live_log.encode("utf-8")

    log_pull_notes = "Skipped (--no-logs)\n"
    if not args.no_logs:
        print_status("Pulling recent game/renderer log files from device...")
        pulled, log_pull_notes = discover_and_pull_game_logs(
            adb, args.package, args.include_private_logs)
        bundle.update(pulled)

    model_tag = re.sub(r"[^A-Za-z0-9._-]+", "_", props.get("ro.soc.model")
                       or props.get("ro.product.model") or "android").strip("_")
    stamp = dt.datetime.now().strftime("%Y%m%d-%H%M%S")
    out_path = (Path(args.output) if args.output
                else Path.cwd() / f"bamboo-debug-{model_tag}-{stamp}.zip")

    out_path.parent.mkdir(parents=True, exist_ok=True)

    runtime_env_bytes = bundle.get("game-logs/runtime-env.txt")
    runtime_env_txt = (runtime_env_bytes.decode("utf-8", errors="replace") if runtime_env_bytes
                       else None)

    summary = build_summary(
        package=args.package,
        props=props,
        pids=pids,
        gpu_display=gpu_txt,
        game_threads=game_threads_latest,
        bamboo_log=bamboo_log,
        live_log=live_log,
        runtime_env_txt=runtime_env_txt,
        log_pull_notes=log_pull_notes,
        files_in_zip=["SUMMARY.txt", *bundle.keys()],
    )
    bundle["SUMMARY.txt"] = summary.encode("utf-8")

    with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for name in sorted(bundle.keys()):
            zf.writestr(name, redact_text(bundle[name].decode("utf-8", errors="replace")))

    print_status(f"Done! Saved debug bundle to: {out_path.resolve()}")
    print_status("Review the ZIP for personal data before sharing it.")

    return 0


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.default_int_handler)
    sys.exit(main())
