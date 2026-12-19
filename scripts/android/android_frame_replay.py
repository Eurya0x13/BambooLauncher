#!/usr/bin/env python3
"""Benchmark Android GLFW ball pacing with replayed work or a live 3D scene."""

import argparse
from bisect import bisect_left
from collections import Counter, defaultdict
from contextlib import suppress
import csv
import hashlib
import io
import json
import math
from pathlib import Path
import re
import shlex
import statistics
import subprocess
import time
import uuid

from android_frame_capture import Device
from android_frame_report import FRAME_RETURN, parse_frame_markers, read_present_history


PACKAGE = "com.eurya0x13.bamboo.launcher.ballreplay"
GAME_PACKAGE = "com.eurya0x13.bamboo.launcher.ballgame"
DEADLINE_PACKAGE = GAME_PACKAGE + ".traceqa"
DEADLINE_BENCHMARKS = ("deadline", "present")
ACTIVITY_NAME = "/dev.bamboo.game.GameActivity"
GAME_FRAMES = 600
PRESENTATION_EDGE_TRIM = 8
BENCHMARK = "files/ball-benchmark"
INPUT = "files/mc-work-us.txt"
RESULT = "files/ball-replay.tsv"
DONE = "files/ball-replay-done"


def trace_config(duration_ms, package=PACKAGE):
    buffer_kb = 65536 if package == DEADLINE_PACKAGE else 8192
    gfx = 'atrace_categories: "gfx"' if package == DEADLINE_PACKAGE else ""

    return f'''buffers {{ size_kb: {buffer_kb} fill_policy: RING_BUFFER }}
duration_ms: {duration_ms}
data_sources {{ config {{
  name: "linux.ftrace"
  ftrace_config {{
    ftrace_events: "ftrace/print"
    {gfx}
    atrace_apps: "{package}"
    atrace_apps: "{package}:game"
  }}
}} }}
'''


def capture_layer(device, layer, seconds, package=PACKAGE):
    script = f'''
set -e
i=0
while [ "$i" -lt {seconds * 4} ]; do
    printf 'SNAPSHOT %s\\n' "$i"
    dumpsys SurfaceFlinger --latency {shlex.quote(layer)}
    i=$((i + 1))
    case "$(run-as {package} tail -n 1 {RESULT} 2>/dev/null || true)" in
        '# status'*)
            sleep .25
            printf 'SNAPSHOT %s\\n' "$i"
            dumpsys SurfaceFlinger --latency {shlex.quote(layer)}
            exit 0
            ;;
    esac
    sleep .25
done
exit 1
'''
    result = device.run("shell", "-T", "sh", "-s", source=script,
                        timeout=seconds + 25, check=False)

    if result.returncode:
        raise ValueError(result.stderr.strip() or "ball benchmark did not finish")

    # The activity can be focused before it submits its first buffer.
    blocks = re.split(r"(?m)^SNAPSHOT \d+\s*\n", result.stdout)[1:]
    for i, block in enumerate(blocks):
        rows = (line.split() for line in block.splitlines()[1:])
        if any(len(row) == 3 and row[1].isdigit() and 0 < int(row[1]) < 2**63 - 1 for row in rows):
            return "".join(f"SNAPSHOT {j}\n{content}" for j, content in enumerate(blocks[i:]))

    raise ValueError("no presented buffers on the ball layer")


def capture(device, work_text, frame_count, output, *, benchmark=None, target_fps=None):
    game = work_text is None
    package = (DEADLINE_PACKAGE if benchmark in DEADLINE_BENCHMARKS else GAME_PACKAGE if game
               else PACKAGE)
    process = package + ":game"
    activity = package + ACTIVITY_NAME
    seconds = 60 if benchmark else max(30, math.ceil(frame_count / 20) + 10)
    config = trace_config((seconds + 15) * 1000, package)

    (output / "trace.pbtxt").write_text(config)
    remote = f"/data/misc/perfetto-traces/bamboo-ball-{uuid.uuid4().hex}.pftrace"
    trace_pid = None
    game_pid = None
    report_path = output / "ball-replay.tsv"

    try:
        device.shell("run-as", package, "mkdir", "-p", "files")
        stale = (RESULT, DONE, BENCHMARK) if game else (RESULT, DONE)
        device.shell("run-as", package, "rm", "-f", *stale)

        if benchmark:
            device.shell("run-as", package, "sh", "-c", f"cat > {BENCHMARK}",
                         source=f"{benchmark} {target_fps}\n")
        elif game:
            device.shell("run-as", package, "touch", BENCHMARK)
        else:
            device.shell("run-as", package, "sh", "-c", f"cat > {INPUT}", source=work_text)

        (output / "thermal-before.txt").write_text(device.shell("dumpsys", "thermalservice") + "\n")
        trace_pid = device.shell("perfetto", "--background-wait", "--txt", "-c", "-", "-o", remote,
                                 source=config, timeout=20)

        if not re.fullmatch(r"[1-9][0-9]*", trace_pid):
            raise ValueError(f"unexpected Perfetto PID: {trace_pid}")

        device.shell("am", "start", "-W", "-n", activity, timeout=20)

        for _ in range(25):
            try:
                game_pid = device.pid(process)
                layer = device.layer(activity, None)
                break
            except ValueError:
                time.sleep(0.2)
        else:
            raise ValueError("ball window did not acquire a SurfaceFlinger layer")

        print(f"Capturing both ball arms on {layer}", flush=True)

        if benchmark in DEADLINE_BENCHMARKS:
            (output / "displays.txt").write_text(
                device.shell("dumpsys", "SurfaceFlinger", "--display-id") + "\n")

        (output / "surface-latency.txt").write_text(capture_layer(device, layer, seconds, package))
        report_path.write_text(device.shell("run-as", package, "cat", RESULT) + "\n")
        (output / "thermal-after.txt").write_text(device.shell("dumpsys", "thermalservice") + "\n")

        if device.pid(process) != game_pid or device.layer(activity, None) != layer:
            raise ValueError("Android replaced the ball process or surface during sampling")

        (output / "ball.png").write_bytes(subprocess.check_output(
            [*device.command, "exec-out", "screencap", "-p"], timeout=10))
        device.shell("kill", "-TERM", trace_pid, check=False)
        device.shell("sh", "-c", f'''for i in $(seq 1 60); do
            if ! grep -q '(perfetto) [^Z]' /proc/{trace_pid}/stat 2>/dev/null; then
                test -s {remote}
                exit $?
            fi
            sleep .25
        done
        exit 1''', timeout=20)
        trace_pid = None
        device.run("pull", remote, str(output / "frames.pftrace"), timeout=30)
    finally:
        if game_pid is not None:
            with suppress(OSError, subprocess.TimeoutExpired):
                logs = device.run("logcat", "-d", f"--pid={game_pid}", "-s", "BambooGame:I",
                                  timeout=8, check=False).stdout
                (output / "bamboo.log").write_text(logs)

        if not report_path.exists():
            with suppress(OSError, subprocess.TimeoutExpired):
                report = device.shell("run-as", package, "cat", RESULT, check=False, timeout=5)
                if report:
                    report_path.write_text(report + "\n")

        cleanup = [("run-as", package, "touch", DONE), ("am", "force-stop", package)]
        if game:
            cleanup.append(("run-as", package, "rm", "-f", BENCHMARK))

        if trace_pid and re.fullmatch(r"[1-9][0-9]*", trace_pid):
            cleanup.append(("kill", "-TERM", trace_pid))

        cleanup.append(("rm", "-f", remote))

        for command in cleanup:
            with suppress(OSError, subprocess.TimeoutExpired):
                device.shell(*command, check=False, timeout=5)


def trace_rows(trace_processor, output, query, name="arms"):
    sql = output / f"{name}.sql"
    sql.write_text(query)
    trace = subprocess.run([trace_processor, "-q", str(sql), str(output / "frames.pftrace")],
                           capture_output=True, text=True, timeout=25)
    log_name = "trace-analysis.log" if name == "arms" else f"{name}-trace-analysis.log"
    (output / log_name).write_text(trace.stderr)
    trace.check_returncode()

    return list(csv.DictReader(io.StringIO(trace.stdout)))


def replay_markers(trace_processor, output, frame_count, *, phase_only=False, targeted_arms=()):
    rows = trace_rows(trace_processor, output, '''SELECT arm.name,
       COUNT(DISTINCT arm.id) AS sections,
       COUNT(CASE event.name WHEN 'BFR ball swap' THEN 1 END) AS swaps,
       COUNT(CASE event.name WHEN 'BFP composition target' THEN 1 END) AS targets,
       COUNT(CASE WHEN event.name GLOB 'BAMBOO_FTARGET *' THEN 1 END) AS presentation_requests,
       COUNT(CASE event.name WHEN 'BFP GLFW swap' THEN 1 END) AS native_swaps,
       COUNT(CASE event.name WHEN 'BFP filament native zero' THEN 1 END) AS interval_zero_swaps,
       COUNT(CASE event.name WHEN 'BFR post-swap wait' THEN 1 END) AS post_swap_waits,
       COUNT(CASE event.name WHEN 'BFR begin-frame wait' THEN 1 END) AS begin_frame_waits
FROM slice AS arm LEFT JOIN slice AS event
  ON event.track_id = arm.track_id AND event.ts >= arm.ts AND event.ts < arm.ts + arm.dur
  AND (event.name IN ('BFR ball swap', 'BFP composition target', 'BFR post-swap wait',
                      'BFR begin-frame wait', 'BFP GLFW swap', 'BFP filament native zero')
       OR event.name GLOB 'BAMBOO_FTARGET *')
WHERE arm.name IN ('BFR A', 'BFR B') AND arm.dur > 0
GROUP BY arm.name;
''')
    markers = {row["name"][-1]: {key: int(value) for key, value in row.items() if key != "name"}
               for row in rows}

    if (set(markers) != {"A", "B"} or
            any(m["sections"] != 1 or m["swaps"] != frame_count for m in markers.values())):
        raise ValueError(f"the trace did not show the expected swaps and waits: {markers}")

    for arm, counters in markers.items():
        begin_frame = arm == "B" or arm in targeted_arms
        if (counters["begin_frame_waits"] != (frame_count if begin_frame else 0) or
                (begin_frame and (counters["post_swap_waits"] or counters["targets"]))):
            raise ValueError(f"the trace did not show a single wait path in arm {arm}: {counters}")

        if (counters["presentation_requests"] != (frame_count if arm in targeted_arms else 0)
                and phase_only):
            raise ValueError(
                f"unexpected native EGL presentation requests in arm {arm}: {counters}")

    if phase_only:
        if markers["A"]["targets"] or any(m["interval_zero_swaps"]
                                          or m["native_swaps"] != frame_count
                                          for m in markers.values()):
            raise ValueError(f"the phase comparison left the ordinary EGL path: {markers}")
    elif not markers["A"]["targets"] or not markers["A"]["post_swap_waits"]:
        raise ValueError(f"the trace did not exercise the post-swap pacing baseline: {markers}")

    return markers


def filament_markers(trace_processor, output, frames, fps):
    rows = trace_rows(trace_processor, output, '''SELECT s.id, s.name, s.ts, s.dur, s.track_id,
       COALESCE((SELECT id FROM ancestor_slice(s.id) WHERE name IN ('BFR A', 'BFR C')),
                -1) AS arm_id,
       COALESCE((SELECT id FROM ancestor_slice(s.id) WHERE name = 'BFR filament frame'),
                -1) AS frame_id,
       COALESCE((SELECT id FROM ancestor_slice(s.id) WHERE name = 'BFR ball swap'), -1) AS swap_id
FROM slice s WHERE s.name IN ('BFR A', 'BFR B', 'BFR C', 'BFR ball swap', 'BFR filament frame',
    'BFR filament wait', 'BFR post-swap wait', 'BFR begin-frame wait', 'BFP GLFW swap',
    'BFP composition target', 'BFP filament target', 'BFP filament fallback',
    'BFP filament native zero')
ORDER BY s.ts, s.id;
''')
    in_arm, in_frame, in_swap = defaultdict(list), defaultdict(list), defaultdict(list)
    arms = [event for event in rows if event["name"] in ("BFR A", "BFR B", "BFR C")]

    if ([event["name"] for event in arms] != ["BFR A", "BFR C"]
            or arms[0]["track_id"] != arms[1]["track_id"]):
        raise ValueError("expected one A arm followed by one C arm on the same render thread")

    for event in rows:
        for key in ("id", "ts", "dur", "arm_id", "frame_id", "swap_id"):
            event[key] = int(event[key])
        in_arm[event["arm_id"]].append(event)
        in_frame[event["frame_id"]].append(event)
        in_swap[event["swap_id"]].append(event)

    counts = {}
    offset_low, offset_high = -math.inf, math.inf
    previous_arm_end = 0

    for arm, section in zip(("A", "C"), arms):
        events = in_arm[section["id"]]
        names = Counter(event["name"] for event in events)
        swaps = [event for event in events if event["name"] == "BFR ball swap"]
        expected = len(frames[arm])
        c_names = ("BFR filament frame", "BFR filament wait", "BFP filament target",
                   "BFP filament fallback", "BFP filament native zero")

        if (section["dur"] <= 0 or section["ts"] < previous_arm_end or len(swaps) != expected
                or any(event["dur"] < 0 for event in events) or names["BFR begin-frame wait"]):
            raise ValueError(
                f"invalid trace boundaries or swaps for Filament arm {arm}: {dict(names)}")

        previous_arm_end = section["ts"] + section["dur"]
        if arm == "A":
            swap_ids = {swap["id"] for swap in swaps}
            if (any(names[name] for name in c_names) or names["BFR post-swap wait"] > expected
                    or names["BFP GLFW swap"] != expected
                    or any(event["swap_id"] not in swap_ids for event in events
                           if event["name"] == "BFP composition target")
                    or (fps == 120 and names["BFP composition target"])):
                raise ValueError(f"unexpected pacing route for Filament arm A: {dict(names)}")
        elif (names["BFR post-swap wait"] or names["BFP composition target"]
              or names["BFR filament frame"] != expected
              or names["BFP filament native zero"] != expected
              or names["BFP filament target"] + names["BFP filament fallback"] != expected):
            raise ValueError(f"unexpected pacing route for Filament arm C: {dict(names)}")

        sections = [event["id"] for event in events if event["name"] == "BFR filament frame"]
        wait_count = 0

        for index, (row, swap) in enumerate(zip(frames[arm], swaps)):
            at_swap = Counter(event["name"] for event in in_swap[swap["id"]])

            # Both trace and TSV bracket the same call, allowing for one clock offset.
            offset_low = max(offset_low, swap["ts"] - int(row["swap_enter_ns"]))
            offset_high = min(offset_high, swap["ts"] + swap["dur"] - int(row["swap_return_ns"]))

            if arm == "A":
                if at_swap["BFP GLFW swap"] != 1 or at_swap["BFP composition target"] > 1:
                    raise ValueError(f"missing native baseline route at A frame {index}")
                continue

            waits = [event for event in in_frame[sections[index]]
                     if event["name"] == "BFR filament wait"]
            waited, fallback, zero = (
                int(row[key]) for key in ("c_waited", "c_fallback", "c_native_zero"))

            if (swap["frame_id"] != sections[index] or len(waits) != waited or waited not in (0, 1)
                    or fallback not in (0, 1) or zero != 1
                    or at_swap["BFP filament native zero"] != zero
                    or at_swap["BFP filament fallback"] != fallback
                    or at_swap["BFP filament target"] != 1 - fallback):
                raise ValueError(
                    f"wait or submitted route disagrees with the trace at C frame {index}")

            if waits:
                wait_end = waits[0]["ts"] + waits[0]["dur"]
                offset_low = max(offset_low, wait_end - int(row["work_start_ns"]))
                wait_count += 1

        if wait_count != names["BFR filament wait"] or offset_low > offset_high:
            raise ValueError(f"Filament arm {arm} has an unmatched wait or swap timestamp")

        counts[arm] = dict(targets=names["BFP composition target"],
                           post_swap_waits=names["BFR post-swap wait"],
                           begin_frame_waits=0, baseline_glfw_swaps=names["BFP GLFW swap"],
                           filament_pre_frame_waits=wait_count,
                           filament_targets=names["BFP filament target"],
                           filament_fallbacks=names["BFP filament fallback"],
                           filament_native_zero_swaps=names["BFP filament native zero"])

    return counts


def heavy_geometry(lines, frame_count, arms):
    geometry = [line.split("\t")[1:] for line in lines if line.startswith("# geometry\t")]
    sizes = [values for values in geometry if len(values) == 2]
    totals = [values for values in geometry if len(values) == 3]

    if (len(geometry) != 3 or len(sizes) != 1
            or tuple(sorted(values[0] for values in totals)) != arms):
        raise ValueError("missing per-frame geometry or submitted geometry totals")

    triangles, draws = map(int, sizes[0])
    if min(triangles, draws) <= 0:
        raise ValueError("invalid heavy scene geometry")

    result = {"triangles_per_frame": triangles, "draw_calls_per_frame": draws}
    for arm, total_draws, total_triangles in totals:
        if (int(total_draws) != frame_count * draws
                or int(total_triangles) != frame_count * triangles):
            raise ValueError(f"arm {arm} reported different geometry totals than expected")
        result[arm] = dict(triangles=int(total_triangles), draw_calls=int(total_draws))

    return result


def filament_timing(rows):
    retargets = unplanned = 0
    for row in rows:
        begin, deadline, present = (
            int(row[key]) for key in ("begin_frame_ns", "deadline_ns", "present_ns"))
        preferred_deadline, preferred_present = (
            int(row[f"c_preferred_{key}_ns"]) for key in ("deadline", "present"))
        submitted_deadline, submitted_present = (
            int(row[f"c_submitted_{key}_ns"]) for key in ("deadline", "present"))
        requested, fallback, retargeted = (
            int(row[key]) for key in ("c_requested_ns", "c_fallback", "c_retargeted"))

        if (not 0 < begin < preferred_deadline < preferred_present
                or not ((deadline == present == 0) or begin < deadline < present)
                or requested <= 0):
            raise ValueError(f"invalid preferred or planned timing at C frame {row['frame']}")

        if fallback:
            if submitted_deadline or submitted_present or retargeted:
                raise ValueError(f"fallback retained a submitted target at C frame {row['frame']}")
        elif (not (begin < submitted_deadline < submitted_present and requested < submitted_present)
              or retargeted != int(submitted_present != present)):
            raise ValueError(f"invalid submitted target at C frame {row['frame']}")

        retargets += retargeted
        unplanned += present == 0

    return dict(filament_retargeted_swaps=retargets, filament_unplanned_frames=unplanned)


def deadline_evidence(trace_processor, output, frames_by_arm, panel_ns, *, targeted_arms=()):
    rows = trace_rows(trace_processor, output, '''
    SELECT 'frame-marker' AS kind, name, ts AS stamp FROM slice WHERE name GLOB 'BAMBOO_F* *'
    UNION ALL
    SELECT 'frame-queue', parent.name, q.ts + q.dur FROM slice q JOIN ancestor_slice(q.id) parent
    WHERE q.name = 'queueBuffer' AND q.dur >= 0 AND parent.name GLOB 'BAMBOO_FSWAP *'
      AND NOT EXISTS (SELECT 1 FROM ancestor_slice(q.id) ancestor
                      WHERE ancestor.name = 'queueBuffer')
    UNION ALL
    SELECT 'hardware', t.name, c.ts FROM counter c JOIN counter_track t ON t.id=c.track_id
    WHERE t.name GLOB 'HW_VSYNC_*'
    UNION ALL
    SELECT 'data-loss', name, value FROM stats WHERE severity='data_loss' AND value>0;
    ''', name="deadlines")

    if any(r["kind"] == "data-loss" for r in rows):
        raise ValueError("Perfetto reported data loss in the ball calibration or comparison")

    returns = [(int(r["stamp"]), m) for r in rows if (m := FRAME_RETURN.fullmatch(r["name"]))]
    if not returns:
        raise ValueError("missing native EGL swap and frame timestamp markers")

    offset = int(statistics.median(stamp - int(m[6]) for stamp, m in returns if int(m[6]) > 0))
    native, queues, bindings = parse_frame_markers(rows, offset)
    ordered = sorted((f["swap_begin_monotonic_ns"], key, f) for key, f in native.items()
                     if "swap_begin_monotonic_ns" in f)
    starts = [start for start, _, _ in ordered]
    primary = re.search(r"(?m)^Display (\d+)", (output / "displays.txt").read_text())
    hw_track = f"HW_VSYNC_{primary[1]}" if primary else ""
    hardware = sorted({int(r["stamp"]) - offset for r in rows
                       if r["kind"] == "hardware" and r["name"] == hw_track})

    results, all_frames = {}, []

    for arm, frames in frames_by_arm.items():
        interior = frames[PRESENTATION_EDGE_TRIM:-PRESENTATION_EDGE_TRIM]
        labels, planned_late, long_gaps, shifts = [], Counter(), Counter(), Counter()
        feedback_sequences, present_errors = [], []
        previous_present = previous_target = previous_shift = 0

        for row in interior:
            draw, enter, returned, cutoff, target = (int(row[key]) for key in (
                "work_start_ns", "swap_enter_ns", "swap_return_ns", "deadline_ns", "present_ns"))
            left, right = bisect_left(starts, enter), bisect_left(starts, returned + 1)

            if right - left != 1:
                raise ValueError(f"expected one native EGL swap for arm {arm} frame {row['frame']}")

            swap, key, frame = ordered[left]
            request = frame.get("target_present_monotonic_ns", 0)

            if not frame.get("swap_succeeded") or bool(request) != (arm in targeted_arms):
                raise ValueError(f"unexpected native EGL swap result or timestamp in arm {arm}")

            times = frame["timestamps"]
            reported_request, gpu, latch, presented = [max(0, times.get(field, 0)) for field in (
                "requested_present", "rendering_complete", "composition_latch", "display_present")]

            if request and (not target - panel_ns < request < target
                    or reported_request != request):
                raise ValueError(
                    f"EGL did not report the requested time for {arm} frame {row['frame']}")

            # EGL echoes the display request when it is explicit. The trace
            # provides the return from queueBuffer separately from that time.
            completions = queues[key]
            queue = (completions[0] if len(completions) == 1
                     else 0) if targeted_arms else reported_request

            if targeted_arms:
                feedback = int(row["present_feedback_sequence"])
                phase_error = int(row["present_error_ns"])
                present_errors.append(phase_error)

                if feedback:
                    source = native.get((*key[:2], feedback), {})
                    source_present = source.get("timestamps", {}).get("display_present", 0)

                    if (arm not in targeted_arms or feedback >= key[2] or
                            not source.get("target_present_monotonic_ns") or
                            not 0 < source_present <= draw):
                        raise ValueError(
                            f"invalid EGL present feedback for {arm} frame {row['frame']}")

                    feedback_sequences.append(feedback)

            shift = round((presented - target) / panel_ns) if presented and target else 0
            if presented and target:
                shifts[shift] += 1

                if shift > 0:
                    if not cutoff or not gpu or not queue:
                        planned_late["unresolved"] += 1
                    elif (swap if targeted_arms else queue) > cutoff + 250_000:
                        planned_late["submission_late"] += 1
                    elif gpu > cutoff + 250_000:
                        planned_late["gpu_late"] += 1
                    elif targeted_arms and queue > cutoff + 250_000:
                        planned_late["queue_return_after_deadline"] += 1
                    elif max(queue, gpu) < cutoff - 250_000:
                        planned_late["ready_before_deadline"] += 1
                    else:
                        planned_late["deadline_boundary"] += 1

            gap = (round((presented - previous_present) / panel_ns)
                   if presented and previous_present else 0)
            planned_gap = (round((target - previous_target) / panel_ns)
                           if target and previous_target else 0)

            if gap >= 3 and planned_gap:
                long_gaps[planned_gap, previous_shift, shift] += 1

            if presented:
                previous_present = presented
                previous_target = target
                previous_shift = shift

            labels.append(dict(arm=arm, frame=int(row["frame"]), egl_frame_id=frame["egl_frame_id"],
                               draw_ns=draw, native_swap_ns=swap, queued_ns=queue,
                               gpu_complete_ns=gpu,
                               latch_ns=latch, actual_present_ns=presented,
                               planned_deadline_ns=cutoff,
                               planned_present_ns=target, present_gap_vblanks=gap,
                               planned_gap_vblanks=planned_gap, actual_minus_planned_vblanks=shift,
                               egl_presentation_request_ns=request))

        begin, end = labels[0]["native_swap_ns"], labels[-1]["native_swap_ns"]
        pulses = [t for t in hardware if begin <= t <= end]
        gaps = [y - x for x, y in zip(pulses, pulses[1:])]
        period = statistics.median(gaps) if gaps else 0
        coverage = (pulses[-1] - pulses[0]) / (end - begin) if len(pulses) > 1 else 0
        hw = dict(events=len(pulses), span_fraction=coverage,
                  median_hz=(1e9 / period if period else None),
                  verified_120hz=(coverage >= .8 and abs(period - panel_ns) < 500_000))
        gpu_ms = [(r["gpu_complete_ns"] - r["draw_ns"]) / 1e6 for r in labels
                  if r["gpu_complete_ns"]]
        scans = [r["actual_present_ns"] for r in labels if r["actual_present_ns"]]
        scan_gaps = [b - a for a, b in zip(scans, scans[1:]) if b > a]
        periods = [round(ns / panel_ns) for ns in scan_gaps]
        scanout_period = sum(scan_gaps) / sum(periods) if sum(periods) else None
        gpu_to_scanout = [(r["actual_present_ns"] - r["gpu_complete_ns"]) / 1e6 for r in labels
                          if r["actual_present_ns"] and r["gpu_complete_ns"]]
        draw_to_scanout = [(r["actual_present_ns"] - r["draw_ns"]) / 1e6 for r in labels
                           if r["actual_present_ns"]]

        draw_to_scanout.sort()
        results[arm] = dict(hardware_vsync=hw, egl_frames=len(labels), gpu_timestamps=len(gpu_ms),
                            present_timestamps=len(scans),
                            scanout_period_ms=scanout_period / 1e6 if scanout_period else None,
                            median_gpu_complete_to_scanout_ms=statistics.median(gpu_to_scanout)
                                    if gpu_to_scanout else None,
                            median_draw_to_scanout_ms=statistics.median(draw_to_scanout)
                                    if draw_to_scanout else None,
                            p95_draw_to_scanout_ms=draw_to_scanout[
                                math.ceil(.95 * len(draw_to_scanout)) - 1]
                                if draw_to_scanout else None,
                            median_draw_to_gpu_complete_ms=statistics.median(gpu_ms) if gpu_ms
                                    else None,
                            actual_minus_planned_vblanks=dict(sorted(shifts.items())),
                            late_planned_presents_by_cause=dict(planned_late),
                            long_gap_endpoints=[
                                dict(planned_gap_vblanks=plan, previous_shift_vblanks=prev,
                                                     current_shift_vblanks=cur, count=count)
                                for (plan, prev, cur), count in sorted(long_gaps.items())])

        if targeted_arms:
            if ((arm in targeted_arms and not feedback_sequences) or
                    any(a >= b for a, b in zip(feedback_sequences, feedback_sequences[1:])) or
                    any(abs(error) > panel_ns // 2 for error in present_errors)):
                raise ValueError(
                    f"invalid presentation feedback sequence or correction in arm {arm}")

            results[arm].update(feedback_updates=len(feedback_sequences),
                                present_error_range_ms=[min(present_errors) / 1e6,
                                                        max(present_errors) / 1e6])

        all_frames.extend(labels)

    with (output / "frame-evidence.csv").open("w", newline="") as file:
        writer = csv.DictWriter(file, fieldnames=tuple(all_frames[0]))
        writer.writeheader()
        writer.writerows(all_frames)

    first_draw = all_frames[0]["draw_ns"]
    startup_pulses = [stamp for stamp in hardware if 0 < first_draw - stamp <= 2e9]
    startup_period = ((startup_pulses[-1] - startup_pulses[0]) / (len(startup_pulses) - 1)
                      if len(startup_pulses) > 1 else None)

    return dict(hardware_track=hw_track, startup_hardware_vsync_events=len(startup_pulses),
                startup_hardware_period_ms=startup_period / 1e6 if startup_period else None,
                egl_clock_probe=list(bindings.values()), arms=results)


def summarize(trace_processor, output, workload, *, benchmark=None, target_fps=None):
    game = workload is None
    frame_count = GAME_FRAMES if game else len(workload)
    lines = (output / "ball-replay.tsv").read_text().splitlines()

    if "# status\tok" not in lines:
        raise ValueError(f"probe failed: {lines[-1] if lines else 'empty replay result'}")

    workload_tags = [line for line in lines if line.startswith("# workload\t")]
    workload_name = "3d-heavy" if benchmark else "3d"

    if game and workload_tags != [f"# workload\t{workload_name}"]:
        raise ValueError(f"the report does not identify the {workload_name} workload")

    if not game and any(tag in ("# workload\t3d", "# workload\t3d-heavy") for tag in workload_tags):
        raise ValueError("use the game mode to summarize the live 3D workload")

    rows = list(csv.DictReader((line for line in lines
            if not line.startswith("#")), delimiter="\t"))

    if len(rows) != 2 * frame_count:
        raise ValueError(
            f"expected {frame_count} measured frames per arm, got {len(rows)} rows in total")

    presents, first_capture, panel_ns = read_present_history(
        (output / "surface-latency.txt").read_text())

    if not 8_250_000 <= panel_ns <= 8_450_000:
        raise ValueError(f"probe needs the actual 120 Hz display mode, got {1e9 / panel_ns:.2f} Hz")

    result = {"refresh_hz": 1e9 / panel_ns, "work_samples": frame_count}
    if game:
        mode = [line for line in lines if line.startswith("# display\t")]
        if len(mode) != 1:
            raise ValueError("expected one 3D display mode")

        fields = re.fullmatch(r"# display\t(\d+)x(\d+)\t(\d+)\t(\d+)\t(\d+)", mode[0])
        if not fields:
            raise ValueError("invalid 3D display mode")

        width, height, physical, effective, revision = map(int, fields.groups())
        if min(width, height, effective) <= 0 or abs(physical / 1000 - result["refresh_hz"]) > .5:
            raise ValueError("reported 3D display mode disagrees with SurfaceFlinger")

        result.update(
            workload=workload_name,
            display=dict(width_px=width, height_px=height, physical_hz=physical / 1000,
                         effective_hz=effective / 1000, revision=revision),
            presentation_edge_trim_frames=PRESENTATION_EDGE_TRIM,
            cpu_draw_to_swap_definition=(
                "Render-thread elapsed time from the start of the scene draw "
                "through GLFW swap entry. Includes driver calls, event polling "
                "and scheduling delays."),
        )

    arms = ("A", "C") if benchmark == "filament" else ("A", "B")
    fractional = benchmark in DEADLINE_BENCHMARKS
    targeted_arms = ("B",) if benchmark == "present" else ()
    target_vblanks = math.ceil(120 / target_fps) if benchmark else 2
    target_ns = round(1e9 / target_fps) if fractional else panel_ns * target_vblanks

    if benchmark:
        if [line for line in lines
            if line.startswith("# benchmark\t")] != [f"# benchmark\t{benchmark}\t{target_fps}"]:
            raise ValueError(f"expected the {target_fps} FPS {benchmark} benchmark")

        result.update(
            benchmark=benchmark,
            run_order=list(arms),
            target_fps=target_fps,
            target_vblanks=None if fractional else target_vblanks,
            target_interval_ms=target_ns / 1e6,
            geometry=heavy_geometry(lines, frame_count, arms),
            presentation_source="Actual SurfaceFlinger layer timestamps "
                                "within each measured swap window",
            draw_and_swap_definition="Render-thread elapsed time from scene "
                                     "draw start through GLFW swap return",
        )
        extra = [line.removeprefix("# ").split("\t") for line in lines
                 if line.startswith(("# gpu_", "# calibration\t"))]

        if extra:
            result["native_load_metadata"] = extra

    frames_by_arm = {arm: [row for row in rows if row["arm"] == arm] for arm in arms}
    for arm, frames in frames_by_arm.items():
        if [int(row["frame"]) for row in frames] != list(range(frame_count)):
            raise ValueError(f"arm {arm} is missing frames or lists them out of order")

        durations = [int(row["work_us"]) for row in frames]
        if game and any(durations):
            raise ValueError(f"arm {arm} has injected replay work in the live 3D workload")

        if not game and durations != workload:
            raise ValueError(f"arm {arm} did not replay the same ordered input")

    markers = (filament_markers(trace_processor, output, frames_by_arm, target_fps)
               if benchmark == "filament" else replay_markers(trace_processor, output, frame_count,
                   phase_only=benchmark == "begin-frame" or fractional,
                   targeted_arms=targeted_arms))

    for arm, frames in frames_by_arm.items():
        # Leave a few frames on both ends so warm-up/transition buffers cannot
        # affect the rate. Both arms use the same workload ordinal bounds.
        interior = frames[PRESENTATION_EDGE_TRIM:-PRESENTATION_EDGE_TRIM]
        starts = [int(row["work_start_ns"]) for row in interior]
        draw_starts = [int(row["draw_start_ns"]) for row in interior] if game else starts
        swaps = [int(row["swap_enter_ns"]) for row in interior]

        if first_capture >= swaps[0] or presents[-1] < swaps[-1]:
            raise ValueError(f"presentation capture does not cover arm {arm}")

        visible = [stamp for stamp in presents if swaps[0] <= stamp < swaps[-1]]
        intervals = [right - left for left, right in zip(visible, visible[1:])]

        if not intervals:
            raise ValueError(f"arm {arm} has no presentation interval")

        callback_frames = frames if game else interior
        eligible = [row for row in callback_frames if int(row["begin_frame_ns"]) > 0]

        if len(eligible) != (0 if arm == "A" else len(callback_frames)):
            raise ValueError(f"arm {arm} exercised the wrong Android frame-opportunity policy")

        callback_times = [int(row["begin_frame_ns"]) for row in eligible]
        if any(b <= a for a, b in zip(callback_times, callback_times[1:])):
            raise ValueError("BeginFrame timestamps were reused or reversed")

        callback_gaps = [round((b - a) / panel_ns)
                         for a, b in zip(callback_times, callback_times[1:])]
        callback_beats = Counter(callback_gaps)

        # The next nominal opportunity is one target interval after each callback.
        late_opportunities = [(row, begin)
                              for row, begin, gap in zip(eligible, callback_times, callback_gaps)
                              if gap > target_vblanks]
        present_beats = Counter(round(ns / panel_ns) for ns in intervals)
        ordered_intervals = sorted(intervals)
        p99 = ordered_intervals[math.ceil(len(intervals) * .99) - 1]
        result[arm] = dict(
            duration_s=(swaps[-1] - swaps[0]) / 1e9,
            draw_fps=(len(draw_starts) - 1) * 1e9 / (draw_starts[-1] - draw_starts[0]),
            displayed_fps=len(intervals) * 1e9 / (visible[-1] - visible[0]),
            visible_frames=len(visible),
            displayed_interval_p99_ms=p99 / 1e6,
            displayed_two_vblanks_pct=100 * present_beats[2] / len(intervals),
            displayed_interval_vblanks=dict(sorted(present_beats.items())),
            median_work_to_swap_ms=statistics.median(b - a for a, b in zip(starts, swaps)) / 1e6,
            median_swap_ms=statistics.median(int(row["swap_return_ns"]) - int(row["swap_enter_ns"])
                                             for row in interior) / 1e6,
            composition_targets=markers[arm]["targets"],
            post_swap_waits=markers[arm]["post_swap_waits"],
            begin_frame_waits=markers[arm]["begin_frame_waits"],
            begin_callbacks=len(eligible),
            begin_callback_interval_vblanks=dict(sorted(callback_beats.items())),
            late_begin_gaps_after_swap_crossed_next_opportunity=sum(
                int(row["swap_return_ns"]) >= begin + target_ns
                        for row, begin in late_opportunities),
            swap_entered_after_platform_deadline=sum(
                0 < int(row["deadline_ns"]) < int(row["swap_enter_ns"]) for row in eligible),
        )

        if game:
            cpu_draw_ns, draw_and_swap_ns = [], []
            for row in frames:
                start, draw, swap, end = (int(row[k]) for k in
                                          ("work_start_ns", "draw_start_ns", "swap_enter_ns",
                                           "swap_return_ns"))

                if not 0 < start <= draw <= swap <= end:
                    raise ValueError(
                        f"invalid draw or swap boundary in arm {arm} frame {row['frame']}")

                cpu_draw_ns.append(swap - draw)

                if benchmark:
                    draw_and_swap_ns.append(end - draw)

            cpu_draw_ns.sort()
            result[arm].update(
                median_cpu_draw_to_swap_ms=statistics.median(cpu_draw_ns) / 1e6,
                p95_cpu_draw_to_swap_ms=cpu_draw_ns[math.ceil(frame_count * .95) - 1] / 1e6,
                p99_cpu_draw_to_swap_ms=cpu_draw_ns[math.ceil(frame_count * .99) - 1] / 1e6,
            )

        if benchmark:
            draw_and_swap_ns.sort()
            result[arm].update(
                displayed_target_vblanks_pct=100 * present_beats[target_vblanks] / len(intervals),
                displayed_interval_median_ms=statistics.median(intervals) / 1e6,
                displayed_interval_p95_ms=ordered_intervals[
                    math.ceil(len(intervals) * .95) - 1] / 1e6,
                p95_draw_and_swap_ms=draw_and_swap_ns[math.ceil(frame_count * .95) - 1] / 1e6,
                max_draw_and_swap_ms=draw_and_swap_ns[-1] / 1e6,
                draw_and_swap_budget_misses=sum(ns > target_ns for ns in draw_and_swap_ns),
            )

        if fractional:
            del result[arm]["displayed_target_vblanks_pct"]
            result[arm]["planned_draw_starts"] = result[arm].pop("begin_callbacks")
            result[arm]["planned_draw_start_interval_vblanks"] = result[arm].pop(
                "begin_callback_interval_vblanks")
            del result[arm]["late_begin_gaps_after_swap_crossed_next_opportunity"]
            beats = [round(ns / panel_ns) for ns in intervals]
            result[arm]["three_intervals_over_four_vblanks_pct"] = (
                100 * sum(sum(beats[i:i + 3]) == 4
                          for i in range(len(beats) - 2)) / (len(beats) - 2))

        if targeted_arms:
            result[arm]["egl_presentation_requests"] = markers[arm]["presentation_requests"]

        if arm == "C":
            result[arm].update({key: value for key, value in markers[arm].items()
                                if key.startswith("filament_")})
            result[arm].update(filament_timing(frames))
        elif benchmark == "filament":
            result[arm]["baseline_glfw_swaps"] = markers[arm]["baseline_glfw_swaps"]

    if fractional:
        result["deadline_evidence"] = deadline_evidence(trace_processor, output,
                                                        frames_by_arm, panel_ns,
                                                        targeted_arms=targeted_arms)

    (output / "summary.json").write_text(json.dumps(result, indent=2) + "\n")

    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("serial")
    parser.add_argument("apk", type=Path)
    parser.add_argument("work", type=Path, nargs="?", help="replay input in microseconds")
    parser.add_argument("output", type=Path)
    parser.add_argument("--game", action="store_true",
                        help="benchmark the 3D ball game without replay input")
    policies = parser.add_mutually_exclusive_group()
    policies.add_argument("--filament", action="store_const", dest="benchmark", const="filament",
                          help="run the heavy 3D Filament pacing comparison")
    policies.add_argument("--begin-frame", action="store_const", dest="benchmark",
                          const="begin-frame",
                          help="compare pre-draw timing at 120 FPS using system EGL")
    policies.add_argument("--deadline", action="store_const", dest="benchmark", const="deadline",
                          help="compare deadline-based draw starts at 90 FPS using system EGL")
    policies.add_argument("--present-feedback", action="store_const",
                          dest="benchmark", const="present",
                          help="compare EGL presentation requests with display feedback at 90 FPS")
    parser.add_argument("--fps", type=int, choices=(60, 90, 120),
                        help="target rate for the heavy 3D comparison")
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    args = parser.parse_args()
    if args.game and args.work is not None:
        parser.error("omit the workload file with --game")

    if not args.game and args.work is None:
        parser.error("provide a workload file for replay or pass --game")

    benchmark = args.benchmark
    if benchmark == "filament" and (not args.game or args.fps not in (60, 120)):
        parser.error("--filament requires --game and --fps {60,120}")

    if benchmark == "begin-frame" and (not args.game or args.fps != 120):
        parser.error("--begin-frame requires --game and --fps 120")

    if benchmark in DEADLINE_BENCHMARKS and (not args.game or args.fps != 90):
        parser.error("--deadline and --present-feedback require --game and --fps 90")

    if args.fps is not None and benchmark is None:
        parser.error("--fps requires a benchmark mode")

    package = (DEADLINE_PACKAGE if benchmark in DEADLINE_BENCHMARKS else GAME_PACKAGE if args.game
               else PACKAGE)
    work_text = workload = None
    frame_count = GAME_FRAMES

    if args.work is not None:
        work_text = args.work.read_text()
        workload = [int(line) for line in work_text.splitlines()]
        if len(workload) < 120 or min(workload) < 0:
            parser.error("need at least 120 nonnegative workload samples in microseconds")
        frame_count = len(workload)

    with args.apk.open("rb") as stream:
        expected = hashlib.file_digest(stream, "sha256").hexdigest()

    args.output.mkdir(parents=True)
    device = Device(args.serial)
    if not args.game and device.shell("pidof", package + ":game", check=False):
        raise ValueError("close the existing ball replay before starting another")

    device.run("install", "-r", str(args.apk), timeout=65)
    build = device.installed_build(package)
    if build["apk_sha256"].get("base.apk") != expected:
        raise ValueError("installed ball app does not match the requested APK")

    (args.output / "build.json").write_text(json.dumps(build, indent=2) + "\n")

    if args.game:
        # Select the benchmark on a fresh start even if interactive play was open.
        device.shell("am", "force-stop", package)
    else:
        (args.output / "work.sha256").write_text(
            hashlib.sha256(work_text.encode()).hexdigest() + "\n")

    capture(device, work_text, frame_count, args.output, benchmark=benchmark, target_fps=args.fps)
    print(json.dumps(summarize(args.trace_processor, args.output, workload,
                               benchmark=benchmark, target_fps=args.fps), indent=2))


if __name__ == "__main__":
    main()
