#!/usr/bin/env python3
"""Capture a running Android game's Perfetto, SurfaceFlinger, and optional APT frame data."""

import argparse
import bisect
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import time
import uuid

from android_frame_report import SECOND, markdown, measure, query, read_present_history
from android_swappy_fence_evidence import export_evidence


BASELINES = ("system-egl", "swappy-upstream", "swappy-bamboo")
BAMBOO = "com.eurya0x13.bamboo.launcher"
SETTINGS = {
    "maxFps", "enableVsync", "renderDistance", "simulationDistance", "graphicsMode",
    "fancyGraphics", "biomeBlendRadius", "inactivityFpsLimit", "fullscreenResolution",
}
LOG_EVENTS = re.compile(
    r"BAMBOO_(FRAME_(POLICY|BASELINE|RATE_VOTE)|DISPLAY_MODE|PRESENT_|SWAP_INTERVAL|SURFACE_|APT_)|"
    r"LWJGL .* renderer:|Android hardware:|Swappy (active|unavailable|swap failed|renderer)")
APT_INIT = re.compile(r"BAMBOO_APT_INIT result=(\d+) swappy_tracer=([01]) "
                      r"file=.*?/(performance-tuner-\d+-\d+\.jsonl)$")
SWAPPY_ASSET = "assets/game/frame-baseline.json"


class Device:
    def __init__(self, serial):
        self.command = ["adb", "-s", serial]

    def run(self, *args, source=None, timeout=20, check=True):
        result = subprocess.run(
            [*self.command, *args], input=source, text=True, capture_output=True, timeout=timeout,
        )

        if check and result.returncode:
            raise ValueError(result.stderr.strip() or result.stdout.strip()
                             or f"adb {args[0]} failed")

        return result

    def shell(self, *args, **kwargs):
        return self.run("shell", "-T", shlex.join(args), **kwargs).stdout.strip()

    def serial_digest(self):
        try:
            result = self.run("shell", "-T", "getprop", "ro.serialno", timeout=5, check=False)
        except subprocess.TimeoutExpired:
            return None

        serial = result.stdout.strip()
        if (result.returncode or serial.casefold() in ("", "unknown", "null", "none", "n/a")
                or not serial.strip("0") or any(c.isspace() for c in serial)):
            return None

        return hashlib.sha256(serial.encode()).hexdigest()

    def pid(self, process):
        pids = self.shell("pidof", process, check=False).split()
        if len(pids) != 1 or not pids[0].isdecimal():
            raise ValueError(f"expected one running process for {process}")
        return int(pids[0])

    def layer(self, activity, requested):
        activities = self.shell("dumpsys", "activity", "activities").splitlines()
        foreground = [line for line in activities if "topResumedActivity" in line]

        if not foreground:
            foreground = [line for line in activities
                          if "ResumedActivity:" in line or "mResumedActivity" in line]

        package, class_name = activity.split("/", 1)
        aliases = {activity}

        if class_name.startswith(package + "."):
            aliases.add(package + "/" + class_name[len(package):])

        if not any(aliases.intersection(line.replace("}", " ").split()) for line in foreground):
            raise ValueError(f"{activity} must remain the resumed Android activity")

        windows = self.shell("dumpsys", "window", "displays").splitlines()
        focused = [line for line in windows if "mCurrentFocus=" in line]

        if focused and not any(
            aliases.intersection(line.replace("}", " ").split()) for line in focused):
            raise ValueError(f"{activity} must hold window focus while sampling")

        layers = self.shell("dumpsys", "SurfaceFlinger", "--list").splitlines()
        if requested:
            if requested not in layers:
                raise ValueError(f"requested SurfaceFlinger layer is missing: {requested}")
            if not any(alias in requested for alias in aliases):
                raise ValueError(f"requested layer does not belong to {activity}: {requested}")
            return requested

        candidates = [line for line in layers
                      if re.fullmatch(re.escape(activity) + r"#[0-9]+", line)]

        if len(candidates) != 1:
            raise ValueError(
                f"expected one game layer for {activity}, found {candidates}; use --layer")

        return candidates[0]

    def installed_build(self, package):
        paths = [line.removeprefix("package:")
                 for line in self.shell("pm", "path", package).splitlines()
                 if line.startswith("package:")]
        bases = [path for path in paths if Path(path).name == "base.apk"]

        if len(bases) != 1:
            raise ValueError(f"expected one base APK for {package}")

        hashes = {}
        for line in self.shell("sha256sum", *paths, timeout=40).splitlines():
            digest, path = line.split(maxsplit=1)
            if re.fullmatch(r"[a-f0-9]{64}", digest):
                hashes[Path(path).name] = digest

        if set(hashes) != {Path(path).name for path in paths}:
            raise ValueError("could not fingerprint all installed APKs")

        manifest = self.shell("unzip", "-p", bases[0], SWAPPY_ASSET, check=False)
        baseline = json.loads(manifest) if manifest else None

        if baseline is not None and (not isinstance(baseline, dict)
                                     or baseline.get("schema_version") != 1
                                     or baseline.get("baseline") not in BASELINES):
            raise ValueError("unrecognized frame-baseline manifest")

        return {"apk_sha256": hashes, "frame_baseline": baseline}


def trace_config(args):
    applications = sorted({args.package, args.process})
    tags = "\n".join(f"      atrace_apps: {json.dumps(name)}" for name in applications)
    frame_timeline = """data_sources { config { name: "android.surfaceflinger.frametimeline" } }
data_sources { config { name: "gpu.renderstages" } }
""" if args.frame_timeline else ""
    fence_events = ""

    if args.fence_trace:
        fence_events = '''      atrace_categories: "sync"
      ftrace_events: "dma_fence/dma_fence_wait_start"
      ftrace_events: "dma_fence/dma_fence_wait_end"
      ftrace_events: "dma_fence/dma_fence_signaled"
'''

    return f"""buffers {{ size_kb: {max(65536, args.seconds * 4096)} fill_policy: RING_BUFFER }}
duration_ms: {min(args.seconds * 1400 + 7500, (args.seconds + 23) * 1000)}
data_sources {{
  config {{
    name: "linux.ftrace"
    ftrace_config {{
      buffer_size_kb: 4096
      drain_period_ms: 150
      ftrace_events: "sched/sched_switch"
      atrace_categories: "gfx"
{fence_events}{tags}
    }}
  }}
}}
data_sources {{ config {{ name: "linux.process_stats"
                       process_stats_config {{ scan_all_processes_on_start: true }} }} }}
{frame_timeline}
"""


def collect(device, args, out, layer):
    config = trace_config(args)
    (out / "trace.pbtxt").write_text(config)
    remote = f"/data/misc/perfetto-traces/bamboo-frames-{uuid.uuid4().hex}.pftrace"
    try:
        result = device.run(
            "shell", "-T", "perfetto", "--background-wait", "--txt", "-c", "-", "-o", remote,
            source=config, timeout=40, check=False,
        )
        (out / "perfetto.log").write_text(result.stdout + result.stderr)

        if result.returncode:
            raise ValueError("Perfetto failed to start; see perfetto.log")

        trace_pid = result.stdout.strip()
        if not re.fullmatch(r"[1-9][0-9]*", trace_pid):
            raise ValueError("Perfetto did not report its background PID; see perfetto.log")

        # Take snapshots on the device so wireless ADB round-trip delays do not drain the ring.
        snapshot_script = f"""
set -e
i=0
while [ "$i" -lt {args.seconds * 4 + 3} ]; do
    printf 'SNAPSHOT %s\n' "$i"
    dumpsys SurfaceFlinger --latency {shlex.quote(layer)}
    i=$((i + 1))
    sleep 0.25
done
"""
        samples = device.shell("sh", "-s", source=snapshot_script, timeout=args.seconds * 2 + 15)
        (out / "surface-latency.txt").write_text(samples + "\n")

        # Wait for this Perfetto process to finish flushing and close the trace.
        wait_script = f"""
for i in $(seq 1 100); do
    # The shell may inspect Perfetto's state even if SELinux blocks kill -0.
    if ! read -r pid name state rest 2>/dev/null < /proc/{trace_pid}/stat ||
       [ "$name" != '(perfetto)' ] || [ "$state" = Z ]; then
        test -s {shlex.quote(remote)}
        exit $?
    fi
    sleep .25
done
exit 1
"""

        try:
            device.shell("sh", "-c", wait_script, timeout=30)
        except ValueError as error:
            raise ValueError("Perfetto did not finish writing the trace") from error

        capture = out / "frames.pftrace"
        device.run("pull", remote, str(capture), timeout=90)

        return samples
    finally:
        # Other Perfetto sessions and their files are unrelated to this capture.
        try:
            device.shell("rm", "-f", remote, timeout=5, check=False)
        except (OSError, subprocess.TimeoutExpired):
            pass


def option_values(device, path):
    if not path:
        return None
    fields = (line.partition(":") for line in device.shell("cat", path).splitlines())
    return {key: value for key, separator, value in fields if separator and key in SETTINGS}


def game_logs(device, pid, out):
    raw = device.run("logcat", "-d", f"--pid={pid}", "-v", "monotonic", "-v", "usec",
                     "-s", "BambooGame:I", "Swappy:I", "SwappyGL:I").stdout
    lines = [line for line in raw.splitlines() if LOG_EVENTS.search(line)]
    (out / "game-frame.log").write_text("\n".join(lines) + "\n")
    return lines


def export_tuningfork(device, package, out, logs):
    for line in reversed(logs):
        init = APT_INIT.search(line)
        if init:
            break
    else:
        return None

    result, tracer, filename = init.groups()
    metadata = {"init_result": int(result), "swappy_tracer": tracer == "1", "report": None}

    if result == "0":
        command = shlex.join(["run-as", package, "cat", f"files/{filename}"])
        try:
            report = device.run("shell", "-T", command, check=False)
        except (OSError, subprocess.TimeoutExpired) as error:
            print(f"APT report unavailable: {error}", file=sys.stderr)
            return metadata

        # The SDK worker may be in the middle of appending its next record.
        complete, newline, _ = report.stdout.rpartition("\n")
        if report.returncode == 0 and complete:
            metadata["report"] = "tuningfork.jsonl"
            (out / metadata["report"]).write_text(complete + newline)

    return metadata


def capture(device, args, scenario):
    out = args.output
    pid = device.pid(args.process)
    layer = device.layer(args.activity, args.layer)
    build = device.installed_build(args.package)
    manifest = build["frame_baseline"]

    if args.expect_baseline and (manifest or {}).get("baseline") != args.expect_baseline:
        raise ValueError(f"installed APK does not declare baseline {args.expect_baseline}")

    if args.fence_trace and not (manifest or {}).get("fence_trace"):
        raise ValueError("--fence-trace requires an APK built with BAMBOO_ANDROID_FENCE_TRACE=1")

    out.mkdir(parents=True, exist_ok=False)
    (out / "pid.txt").write_text(f"{pid}\n")
    (out / "layer.txt").write_text(layer + "\n")
    (out / "scenario.json").write_text(json.dumps(scenario, indent=2, ensure_ascii=False) + "\n")
    device_info = {
        "model": device.shell("getprop", "ro.product.model"),
        "android": device.shell("getprop", "ro.build.version.release"),
        "api_level": device.shell("getprop", "ro.build.version.sdk"),
        "screen_size": device.shell("wm", "size"),
        "surfaceflinger_gles": device.shell(
            "sh", "-c", "dumpsys SurfaceFlinger | sed -n 's/^GLES: //p'",
        ) or None,
    }
    serial_digest = device.serial_digest()
    options = option_values(device, args.options)

    if args.warmup:
        time.sleep(args.warmup)

    (out / "thermal-before.txt").write_text(device.shell("dumpsys", "thermalservice") + "\n")

    if device.pid(args.process) != pid or device.layer(args.activity, args.layer) != layer:
        raise ValueError("game process or Surface changed before sampling")

    samples = collect(device, args, out, layer)
    if device.pid(args.process) != pid or device.layer(args.activity, args.layer) != layer:
        raise ValueError("game process or Surface changed during sampling")

    (out / "thermal-after.txt").write_text(device.shell("dumpsys", "thermalservice") + "\n")

    if option_values(device, args.options) != options:
        raise ValueError("game options changed during sampling")

    logs = game_logs(device, pid, out)
    tuningfork = export_tuningfork(device, args.package, out, logs)

    stamps, first, period = read_present_history(samples)
    end = stamps[bisect.bisect_right(stamps, first + args.seconds * SECOND) - 1]

    if end - first < (args.seconds - 0.5) * SECOND:
        raise ValueError("SurfaceFlinger did not cover the requested sampling window")

    presentation = {
        "window_monotonic_ns": [first, end], "refresh_period_ns": period,
    }

    if args.frame_timeline:
        presentation["frame_timeline"] = True

    if args.cadence_target_vblanks is not None:
        presentation["cadence_target_vblanks"] = args.cadence_target_vblanks

    (out / "presentation.json").write_text(json.dumps(presentation, indent=2) + "\n")
    rates = measure(out, args.trace_processor, args.render_tid,
                    prefer_swappy=args.expect_backend == "swappy")
    trace_health = query(args.trace_processor, out / "frames.pftrace",
                         "SELECT name, idx, value FROM stats WHERE "
                         "value > 0 AND severity = 'data_loss'")
    swaps, swappy = rates["egl_swap_calls"], rates["egl_swaps_in_swappy"]
    backend = ("unknown" if swaps == 0 else "system-egl" if swappy == 0 else
               "swappy" if swappy == swaps else "mixed")
    metadata = {
        "schema_version": 1,
        "serial": args.serial,
        "package": args.package,
        "process": args.process,
        "activity": args.activity,
        "surfaceflinger_layer": layer,
        "surfaceflinger_refresh_hz": SECOND / period,
        "device": device_info,
        "build": build,
        "expected_backend": args.expect_backend,
        "observed_backend_by_swap_trace": backend,
        "options": options,
        "requested_seconds": args.seconds,
        "warmup_seconds": args.warmup,
        "display_mode": next((line for line in reversed(logs)
                              if "BAMBOO_DISPLAY_MODE " in line), None),
        "present_state": next((line for line in reversed(logs)
                               if "BAMBOO_PRESENT_STATE " in line), None),
        "swap_interval": next((line for line in reversed(logs)
                               if "BAMBOO_SWAP_INTERVAL " in line), None),
        "fallback_messages": [line for line in logs
                              if "Swappy " in line and "Swappy active" not in line],
        "trace_data_loss": trace_health,
    }

    if serial_digest:
        metadata["ro_serialno_sha256"] = serial_digest

    if tuningfork is not None:
        metadata["performance_tuner"] = tuningfork

    (out / "capture.json").write_text(json.dumps(metadata, indent=2, ensure_ascii=False) + "\n")
    (out / "rates.json").write_text(json.dumps([rates], indent=2) + "\n")

    if trace_health:
        raise ValueError("Perfetto reported data loss; see capture.json")

    if args.expect_backend and backend != args.expect_backend:
        raise ValueError(f"expected {args.expect_backend}, trace "
                         f"recorded {backend} ({swappy}/{swaps} Swappy swaps)")

    if args.fence_trace:
        evidence = export_evidence(out, args.trace_processor, out / "fence-evidence.csv")
        (out / "fence-evidence.json").write_text(json.dumps(evidence, indent=2) + "\n")

    table = markdown([rates])
    (out / "rates.md").write_text(table + "\n")
    print(table)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for one capture")
    parser.add_argument("--serial", default=os.environ.get("ANDROID_SERIAL"),
                        help="device ADB serial")
    parser.add_argument("--package", default=BAMBOO)
    parser.add_argument("--process", help="game process name, defaults to PACKAGE:game")
    parser.add_argument("--activity", help="foreground component, defaults to Bamboo GameActivity")
    parser.add_argument("--layer", help="exact game layer from dumpsys SurfaceFlinger --list")
    parser.add_argument("--scenario", required=True, type=Path,
                        help="JSON with a workload description and fixture settings")
    parser.add_argument("--options",
                        help="on-device Minecraft options.txt path for selected settings")
    parser.add_argument("--seconds", type=int, default=15, choices=range(3, 61), metavar="3–60")
    parser.add_argument("--warmup", type=int, default=0, metavar="SECONDS")
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    parser.add_argument("--render-tid", type=int,
                        help="game EGL thread, if the process uses several")
    parser.add_argument("--expect-baseline", choices=BASELINES)
    parser.add_argument("--expect-backend", choices=("system-egl", "swappy"))
    parser.add_argument("--frame-timeline", action="store_true",
                        help="capture Android FrameTimeline and available "
                             "GPU render stages in addition to gfx")
    parser.add_argument("--fence-trace", action="store_true",
                        help="include FrameTimeline and available kernel fence events")
    parser.add_argument("--cadence-target-vblanks", type=int, metavar="N",
                        help="reference refresh periods per actual presentation interval")
    args = parser.parse_args()
    if args.fence_trace:
        args.frame_timeline = True
        if (args.expect_backend == "system-egl"
                or args.expect_baseline not in (None, "swappy-upstream")):
            parser.error("--fence-trace observes the upstream Swappy backend")

        args.expect_baseline = "swappy-upstream"
        args.expect_backend = "swappy"

    if not args.serial or args.warmup < 0:
        parser.error("select an ADB serial and a non-negative warmup")

    if args.cadence_target_vblanks is not None and args.cadence_target_vblanks < 1:
        parser.error("--cadence-target-vblanks must be a positive integer")

    args.process = args.process or f"{args.package}:game"
    args.activity = args.activity or f"{args.package}/dev.bamboo.game.GameActivity"

    if not args.activity.startswith(args.package + "/") or not args.activity.split("/", 1)[1]:
        parser.error("--activity must be a component of --package")

    try:
        scenario = json.loads(args.scenario.read_text())
        if (not isinstance(scenario, dict) or not isinstance(scenario.get("workload"), str)
                or not scenario["workload"].strip()):
            raise ValueError("scenario JSON must describe the workload")
        capture(Device(args.serial), args, scenario)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"{args.output}: {error}")


if __name__ == "__main__":
    main()
