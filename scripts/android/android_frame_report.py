#!/usr/bin/env python3
"""Report Android game cadence and queue occupancy from Perfetto and SurfaceFlinger."""

import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
import csv
import io
import json
import re
import statistics
import subprocess
import sys
from pathlib import Path


SECOND = 1_000_000_000
SWAPS = "'eglSwapBuffers','eglSwapBuffersWithDamageKHR','eglSwapBuffersWithDamageEXT'"
FRAME_KEY = r"g=(\d+) b=(\d+) s=(\d+)"
FRAME_SWAP = re.compile(r"BAMBOO_FSWAP " + FRAME_KEY + r" f=(\d+|-)")
FRAME_BEGIN = re.compile(r"BAMBOO_FBEGIN " + FRAME_KEY + r" t=(-?\d+)")
FRAME_RETURN = re.compile(r"BAMBOO_FRET " + FRAME_KEY + r" ok=([01]) e=(\d+) t=(-?\d+)")
FRAME_TIMESTAMP = re.compile(r"BAMBOO_FTS " + FRAME_KEY + r" k=([a-z_]+) t=(-?\d+)")
FRAME_QUERY = re.compile(r"BAMBOO_FQUERY " + FRAME_KEY + r" e=(\d+)")
FRAME_CAPABILITY = re.compile(r"BAMBOO_FCAP g=(\d+) b=(\d+) m=(\d+) why=([a-z_]+)")
FRAME_TARGET = re.compile(r"BAMBOO_FTARGET " + FRAME_KEY + r" t=(\d+) d=(\d+)")
FRAME_DROP = re.compile(r"BAMBOO_FDROP " + FRAME_KEY + r" why=([a-z_]+)")
HOST_SWAP = re.compile(r"BAMBOO_FHOST_SWAP g=(\d+) i=(-?\d+)(?: c=(\d+))?")
HOST_RETURN = re.compile(r"BAMBOO_FHOST_RET g=(\d+) result=([a-z_]+)")
GAME_MARK = re.compile(r"BAMBOO_FGAME c=(\d+) k=([a-z_]+) v=(-?\d+)")
FRAME_MARKERS = {
    "BAMBOO_FSWAP": FRAME_SWAP,
    "BAMBOO_FBEGIN": FRAME_BEGIN,
    "BAMBOO_FRET": FRAME_RETURN,
    "BAMBOO_FTS": FRAME_TIMESTAMP,
    "BAMBOO_FQUERY": FRAME_QUERY,
    "BAMBOO_FCAP": FRAME_CAPABILITY,
    "BAMBOO_FTARGET": FRAME_TARGET,
    "BAMBOO_FDROP": FRAME_DROP,
}
EGL_TIMESTAMP_FIELDS = {
    "req": "requested_present",
    "gpu": "rendering_complete",
    "latch": "composition_latch",
    "comp": "first_composition_start",
    "comp_gpu": "first_composition_gpu_finished",
    "present": "display_present",
    "reads_done": "buffer_reads_done",
    "dequeue_ready": "buffer_dequeue_ready",
}
ACTIVITY_LAYER = re.compile(r"[^/]+/(?P<class>[\w.$]+)#\d+")


def read_present_history(source):
    # Each --latency dump is a ring. An overlap proves we did not skip a ring's worth of frames.
    parts = re.split(r"(?m)^SNAPSHOT (\d+)[ \t]*\r?\n", source)[1:]
    stamps = set()
    previous = set()
    periods = set()

    for index, (number, contents) in enumerate(zip(parts[::2], parts[1::2])):
        lines = contents.strip().splitlines()
        if int(number) != index or not lines or int(lines[0]) <= 0:
            raise ValueError("invalid SurfaceFlinger snapshot sequence or layer")

        periods.add(int(lines[0]))
        batch = set()
        for line in lines[1:]:
            _, actual, _ = map(int, line.split())
            if 0 < actual < 2**63 - 1:
                batch.add(actual)

        if not batch or (index and not previous.intersection(batch)):
            raise ValueError(f"empty or discontinuous presentation history at snapshot {index}")

        if index == 0:
            first_capture = max(batch)

        previous = batch
        stamps.update(batch)

    if len(parts) < 4 or len(stamps) < 2:
        raise ValueError("need overlapping snapshots from the same game layer")

    if len(periods) != 1:
        raise ValueError("SurfaceFlinger refresh period changed within the capture")

    return sorted(stamps), first_capture, periods.pop()


def presentation_window(folder):
    stamps, first_capture, period = read_present_history(
        (folder / "surface-latency.txt").read_text())
    path = folder / "presentation.json"
    recorded = {}

    if path.exists():
        recorded = json.loads(path.read_text())
        if isinstance(recorded, list):
            (recorded,) = recorded

        start, end = recorded["window_monotonic_ns"]
        if start not in stamps or end not in stamps or start < first_capture:
            raise ValueError("recorded window does not match the captured game layer")
    else:
        end = max(stamps)
        start = max(first_capture, end - 15 * SECOND)

    window = [t for t in stamps if start <= t <= end]
    if len(window) < 2:
        raise ValueError("measurement window has fewer than two actual presentations")

    return window, period, recorded


def present_window(folder):
    return presentation_window(folder)[0]


def query(processor, trace, sql):
    result = subprocess.run(
        [processor, "query", "--quiet", "--format", "csv", str(trace), sql],
        capture_output=True, text=True,
    )

    if result.returncode:
        raise ValueError(result.stderr.strip() or "trace processor failed")

    return list(csv.DictReader(io.StringIO(result.stdout)))


def render_rates(stamps):
    intervals = [end - begin for begin, end in zip(stamps, stamps[1:])]
    if not intervals:
        return None, None, 0

    if min(intervals) <= 0:
        raise ValueError("overlapping game frame boundaries")

    count = len(intervals)
    average = count * SECOND / sum(intervals)

    if count < 100:
        return average, None, 0

    tail_count = (count + 99) // 100
    slowest = sorted(intervals, reverse=True)[:tail_count]

    return average, tail_count * SECOND / sum(slowest), tail_count


def cadence(stamps, period, target_vblanks):
    bins = Counter((second - first + period // 2) // period
                   for first, second in zip(stamps, stamps[1:]))
    count = len(stamps) - 1
    repeated = sum(samples for cycles, samples in bins.items() if cycles >= 2)
    result = {
        "refresh_period_ns": period,
        "present_intervals": count,
        "interval_counts_by_vblanks": dict(sorted(bins.items())),
        "intervals_at_least_two_vblanks": repeated,
        "intervals_at_least_two_vblanks_ratio": repeated / count,
    }

    if target_vblanks is not None:
        longer = sum(samples for cycles, samples in bins.items() if cycles > target_vblanks)
        result.update(
            target_vblanks=target_vblanks,
            intervals_above_target=longer,
            intervals_above_target_ratio=longer / count,
        )

    return result


def summarize_queue_track(rows, start, end, offset):
    tracks = defaultdict(list)
    for row in rows:
        tracks[int(row["track_id"])].append(row)

    active = {
        track: samples for track, samples in tracks.items()
        if int(samples[0]["ts"]) < end and int(samples[-1]["ts"]) > start
    }

    if not active:
        return {"state": "unavailable"}

    if len(active) != 1:
        return {
            "state": "ambiguous_tracks",
            "candidates": [{"track_id": track,
                            "pid": int(samples[0]["pid"]), "track_name": samples[0]["name"]}
                           for track, samples in active.items()],
        }

    (track, samples), = active.items()
    result = {
        "track_id": track, "track_name": samples[0]["name"], "pid": int(samples[0]["pid"]),
        "samples_in_window": sum(start <= int(row["ts"]) <= end for row in samples),
    }
    intervals = []
    durations = Counter()

    for earlier, later in zip(samples, samples[1:]):
        left, right = max(start, int(earlier["ts"])), min(end, int(later["ts"]))
        if right <= left:
            continue

        try:
            value = float(earlier["value"])
        except (TypeError, ValueError):
            return {**result, "state": "invalid_counter"}

        if not value.is_integer() or value < 0:
            return {**result, "state": "invalid_counter"}

        depth = int(value)
        durations[depth] += right - left
        left -= offset
        right -= offset

        if intervals and intervals[-1]["buffers"] == depth:
            intervals[-1]["end_monotonic_ns"] = right
        else:
            intervals.append({"start_monotonic_ns": left, "end_monotonic_ns": right,
                              "buffers": depth})

    covered = sum(durations.values())
    if covered == 0:
        return {**result, "state": "unavailable"}

    # ATrace supplies changes. Count each depth for how long it held between observations.
    at_least_two = sum(duration for depth, duration in durations.items() if depth >= 2)
    cumulative = longest_busy = busy = 0

    for interval in intervals:
        length = interval["end_monotonic_ns"] - interval["start_monotonic_ns"]
        busy = busy + length if interval["buffers"] >= 2 else 0
        longest_busy = max(longest_busy, busy)

    for p95_depth in sorted(durations):
        cumulative += durations[p95_depth]
        if 100 * cumulative >= 95 * covered:
            break

    return {
        **result, "state": "observed" if covered == end - start else "partial_window",
        "covered_ns": covered, "coverage_ratio": covered / (end - start),
        "time_at_depth_ns": dict(sorted(durations.items())),
        "mean_buffers": sum(depth * duration for depth, duration in durations.items()) / covered,
        "p95_buffers": p95_depth,
        "at_least_two_ratio": at_least_two / covered,
        "longest_at_least_two_ns": longest_busy,
        "longest_empty_ns": max((interval["end_monotonic_ns"] - interval["start_monotonic_ns"]
                                 for interval in intervals if interval["buffers"] == 0), default=0),
        "intervals": intervals,
    }


def measure_buffer_queue(processor, trace, pid, layer, start, end, offset, surface_generations):
    activity = ACTIVITY_LAYER.fullmatch(layer)
    producer_prefix = ("QueuedBuffer - VRI[" + activity["class"].rsplit(".", 1)[-1] + "]#"
                       if activity else "")
    consumer_name = ("BufferTX - " + layer).replace("'", "''")
    rows = query(processor, trace, f"""
        SELECT CASE WHEN p.pid = {pid} THEN 'window' ELSE 'surfaceflinger' END AS source,
               t.id AS track_id, p.pid, t.name, c.ts, c.value
        FROM process_counter_track t JOIN process p USING (upid)
        JOIN counter c ON c.track_id = t.id
        WHERE t.type = 'atrace_counter' AND (
            (p.pid = {pid} AND '{producer_prefix}' != ''
             AND substr(t.name, 1, {len(producer_prefix)}) = '{producer_prefix}')
            OR (p.name IN ('surfaceflinger', '/system/bin/surfaceflinger')
                AND t.name = '{consumer_name}')
        )
        ORDER BY c.ts, c.id
    """)
    producers = [row for row in rows if row["source"] == "window"
                 and re.fullmatch(r"\d+BLAST#\d+", row["name"][len(producer_prefix):])]
    consumers = [row for row in rows if row["source"] == "surfaceflinger"]

    if len(surface_generations) > 1:
        window = {"state": "ambiguous_surface_generations"}
    else:
        window = summarize_queue_track(producers, start, end, offset)

    return {
        "surfaceflinger_layer": layer, "surface_generations": surface_generations,
        "window_blast_occupancy": window,
        "surfaceflinger_buffer_transactions": summarize_queue_track(consumers, start, end, offset),
    }


def parse_frame_markers(rows, offset):
    frames = defaultdict(lambda: {"timestamps": {}})
    queues = defaultdict(list)
    bindings = {}

    for row in rows:
        name = row["name"]
        marker = name.partition(" ")[0]
        pattern = FRAME_MARKERS.get(marker)
        match = pattern.fullmatch(name) if pattern else None

        if not match:
            continue

        if marker == "BAMBOO_FCAP":
            generation, binding, mask = map(int, match.groups()[:3])
            supported = [field for i, field in enumerate(EGL_TIMESTAMP_FIELDS.values())
                         if mask & (1 << i)]
            bindings[generation, binding] = {
                "surface_generation": generation, "surface_binding": binding,
                "supported_timestamps": supported, "capability": match[4],
            }

            continue

        key = tuple(map(int, match.groups()[:3]))
        if row["kind"] == "frame-queue":
            queues[key].append(int(row["stamp"]) - offset)
            continue

        frame = frames[key]
        if marker == "BAMBOO_FSWAP":
            frame["swap_scope_begin_monotonic_ns"] = int(row["stamp"]) - offset
            frame["egl_frame_id"] = None if match[4] == "-" else int(match[4])
            if row.get("host_id") not in (None, "", "[NULL]"):
                frame["host_attempt_id"] = int(row["host_id"])
        elif marker == "BAMBOO_FBEGIN":
            if int(match[4]) > 0:
                frame["swap_begin_monotonic_ns"] = int(match[4])
        elif marker == "BAMBOO_FRET":
            frame["swap_succeeded"] = match[4] == "1"
            frame["egl_error"] = int(match[5])
            returned = int(match[6])
            frame["swap_return_monotonic_ns"] = returned if returned > 0 else None
        elif marker == "BAMBOO_FTS" and match[4] in EGL_TIMESTAMP_FIELDS:
            frame["timestamps"][EGL_TIMESTAMP_FIELDS[match[4]]] = int(match[5])
        elif marker == "BAMBOO_FQUERY":
            frame["timestamp_query_error"] = int(match[4])
        elif marker == "BAMBOO_FDROP":
            frame["timestamp_poll_end_reason"] = match[4]
        elif marker == "BAMBOO_FTARGET" and int(match[4]) > 0:
            frame["target_present_monotonic_ns"] = int(match[4])
            frame["composition_deadline_monotonic_ns"] = int(match[5]) or None

    return frames, queues, bindings


def describe_timestamp(field, value, supported):
    if value is None:
        state = "unsupported" if supported is not None and field not in supported else "unavailable"
    elif value == -2:
        state = "pending"
    elif field == "first_composition_gpu_finished" and value == 0:
        # EGL reserves zero for frames composited without a compositor GPU pass.
        state = "hardware_composition"
    else:
        state = "observed" if 0 < value < 2**63 - 1 else "invalid"

    return {"status": state, "monotonic_ns": value if state == "observed" else None}


def summarize_queue_latency(frames, end_field):
    durations = []
    unordered = 0

    for frame in frames:
        queued = frame["queue_buffer_complete_monotonic_ns"]
        finish = frame["timestamps"][end_field]["monotonic_ns"]

        if finish is None:
            continue

        if finish < queued:
            unordered += 1
            continue

        durations.append(finish - queued)

    durations.sort()

    return {
        "eligible_frames": len(frames),
        "samples": len(durations),
        "end_before_queue_completion": unordered,
        "median": statistics.median(durations) if durations else None,
        "p95": durations[(95 * len(durations) + 99) // 100 - 1] if durations else None,
    }


def summarize_frame_timeline(rows, displayed, period, offset, target_vblanks):
    pending, queues, bindings = parse_frame_markers(rows, offset)
    frames = []

    for key, frame in sorted(pending.items(), key=lambda item: item[0][2]):
        scope_start = frame.pop("swap_scope_begin_monotonic_ns", None)
        if scope_start is None:
            continue

        start = frame.setdefault("swap_begin_monotonic_ns", scope_start)
        if not displayed[0] <= start <= displayed[-1]:
            continue

        generation, binding, sequence = key
        frame.update(surface_generation=generation, surface_binding=binding,
                     submission_sequence=sequence)
        frame.setdefault("swap_return_monotonic_ns", None)
        frame.setdefault("swap_succeeded", None)
        frame.setdefault("egl_error", None)
        completions = queues[key]
        frame["queue_buffer_completions"] = len(completions)
        frame["queue_buffer_complete_monotonic_ns"] = (
            completions[0] if len(completions) == 1 else None)
        supported = bindings.get((generation, binding), {}).get("supported_timestamps")
        frame["timestamps"] = {
            field: describe_timestamp(field, frame["timestamps"].get(field), supported)
            for field in EGL_TIMESTAMP_FIELDS.values()
        }

        frames.append(frame)

    counts = {field: Counter() for field in EGL_TIMESTAMP_FIELDS.values()}
    native_presented = Counter()
    swap_to_present = []
    explicit_target_comparisons = late_targets = deadline_comparisons = late_deadlines = 0
    target_tolerance = period // 2

    for frame in frames:
        fields = frame["timestamps"]
        for field, timestamp in fields.items():
            counts[field][timestamp["status"]] += 1

        if frame["swap_succeeded"] is not True:
            continue

        present = fields["display_present"]["monotonic_ns"]
        if present is not None:
            native_presented[present] += 1
            elapsed = present - frame["swap_begin_monotonic_ns"]
            if elapsed >= 0:
                swap_to_present.append(elapsed)

            if "target_present_monotonic_ns" in frame:
                explicit_target_comparisons += 1
                late_targets += present > frame["target_present_monotonic_ns"] + target_tolerance

        deadline = frame.get("composition_deadline_monotonic_ns")
        queued = frame["queue_buffer_complete_monotonic_ns"]
        rendered = fields["rendering_complete"]["monotonic_ns"]

        if deadline and queued is not None and rendered is not None:
            deadline_comparisons += 1
            late_deadlines += max(queued, rendered) > deadline

    displayed_stamps = set(displayed)
    for frame in frames:
        present = frame["timestamps"]["display_present"]["monotonic_ns"]
        frame["surfaceflinger_exact_present_match"] = (
            present in displayed_stamps and native_presented[present] == 1
            if frame["swap_succeeded"] is True and present is not None else None
        )

    queued_frames = [frame for frame in frames if frame["swap_succeeded"] is True
                     and frame["queue_buffer_complete_monotonic_ns"] is not None]
    summary = {
        "source": "egl_frame_timestamps" if native_presented else "surfaceflinger_aggregate",
        "swap_attempts": len(frames),
        "swap_successes": sum(frame["swap_succeeded"] is True for frame in frames),
        "swap_failures": sum(frame["swap_succeeded"] is False for frame in frames),
        "swap_results_unavailable": sum(frame["swap_succeeded"] is None for frame in frames),
        "queue_buffer_completions_correlated": sum(
            frame["queue_buffer_complete_monotonic_ns"] is not None for frame in frames),
        "timestamp_states": {field: dict(states) for field, states in counts.items()},
        "surfaceflinger_exact_present_matches": sum(
            native_presented[stamp] == 1 for stamp in displayed),
        "swap_to_display_present_ns": {
            "samples": len(swap_to_present),
            "median": statistics.median(swap_to_present) if swap_to_present else None,
        },
        "queue_completion_to_latch_ns": summarize_queue_latency(queued_frames, "composition_latch"),
        "queue_completion_to_present_ns": summarize_queue_latency(queued_frames, "display_present"),
        "explicit_present_target": {
            "comparable_frames": explicit_target_comparisons,
            "late_frames": late_targets if explicit_target_comparisons else None,
            "late_ratio": late_targets / explicit_target_comparisons if explicit_target_comparisons
                    else None,
            "late_tolerance_ns": target_tolerance,
        },
        "composition_deadline": {
            "comparable_frames": deadline_comparisons,
            "queue_return_or_render_complete_after_deadline_frames": late_deadlines
                    if deadline_comparisons else None,
            "queue_return_or_render_complete_after_deadline_ratio": (
                late_deadlines / deadline_comparisons if deadline_comparisons else None
            ),
        },
    }

    return {
        "frame_selection": "swap_begin_in_surfaceflinger_window",
        "bindings": list(bindings.values()),
        "cadence": cadence(displayed, period, target_vblanks),
        "summary": summary,
        "frames": frames,
    }


def summarize_host_timeline(rows, native_frames, start, end, offset):
    attempts = []
    scopes = []
    states = []
    returns = defaultdict(list)
    game_events = defaultdict(list)

    for row in rows:
        kind = row["kind"]
        if kind == "host-state":
            states.append((int(row["stamp"]) - offset, int(row["end_stamp"]) - offset, row["name"]))

        if kind == "game-mark":
            if match := GAME_MARK.fullmatch(row["name"]):
                frame_id, phase, value = match.groups()
                game_events[int(frame_id)].append({
                    "phase": phase, "monotonic_ns": int(row["stamp"]) - offset,
                    "value": int(value) if phase in ("fps_limit", "pacing_cap", "pacing_receipt",
                                                     "limiter_entry_us", "limiter_return_us",
                                                     "game_fps") else None,
                })

        if kind != "host-scope":
            continue

        stamp = int(row["stamp"]) - offset
        name = row["name"]
        host_id = row["host_id"]
        host_id = int(host_id) if host_id not in ("", "[NULL]", None) else None

        if match := HOST_RETURN.fullmatch(name):
            returns[host_id].append((int(match[1]), match[2]))
            continue

        finish = int(row["end_stamp"]) - offset
        if match := HOST_SWAP.fullmatch(name):
            attempts.append({
                "id": int(row["slice_id"]), "tid": int(row["tid"]),
                "surface_generation_at_entry": int(match[1]),
                "swap_interval_request": int(match[2]),
                "game_frame_id": int(match[3] or 0) or None,
                "start_monotonic_ns": stamp, "end_monotonic_ns": finish,
            })
        else:
            event, _, detail = name.removeprefix("BAMBOO_FHOST_").partition(" bridge=")
            scopes.append({
                "event": event.lower(), "egl_bridge": detail or None,
                "start_monotonic_ns": stamp, "end_monotonic_ns": finish,
                "host_attempt_id": host_id,
            })

    if not attempts:
        return None

    attempts.sort(key=lambda attempt: attempt["start_monotonic_ns"])
    states.sort()
    state_ends = [state[1] for state in states]
    native_by_host = defaultdict(list)

    for frame in native_frames:
        host_id = frame.get("host_attempt_id")
        if host_id is None:
            continue

        native_by_host[host_id].append({
            field: frame[field] for field in ("surface_generation", "surface_binding",
                                             "submission_sequence", "egl_frame_id")
        })

    previous = None
    game_attempts = defaultdict(list)

    for attempt in attempts:
        outcomes = returns[attempt["id"]]
        generation, result = outcomes[0] if len(outcomes) == 1 else (None, None)
        attempt["surface_generation_at_return"] = generation
        attempt["result"] = result
        attempt["native_attempts"] = native_by_host[attempt["id"]]

        if attempt["game_frame_id"] is not None:
            game_attempts[attempt["game_frame_id"]].append(attempt["id"])

        attempt["between_swaps"] = None
        if previous:
            left = previous["end_monotonic_ns"]
            right = attempt["start_monotonic_ns"]

            if start <= left <= right <= end:
                previous_generation = previous["surface_generation_at_return"]
                duration_by_state = Counter()

                for i in range(bisect_right(state_ends, left), len(states)):
                    state_start, state_end, state = states[i]
                    if state_start >= right:
                        break
                    duration_by_state[state] += min(state_end, right) - max(state_start, left)

                attempt["between_swaps"] = {
                    "previous_attempt_id": previous["id"],
                    "same_surface_generation": (previous_generation
                                                == attempt["surface_generation_at_entry"]
                                                if previous_generation is not None else None),
                    "start_monotonic_ns": left, "end_monotonic_ns": right,
                    "thread_state_ns": dict(duration_by_state),
                    "thread_state_unobserved_ns": right - left - sum(duration_by_state.values()),
                }

        previous = attempt

    result = {"attempts": attempts, "scopes": scopes}
    if game_events or game_attempts:
        all_game_ids = game_events.keys() | game_attempts.keys()
        result["game_frames"] = [
            {"id": frame, "tid": attempts[0]["tid"],
             "host_attempt_ids": game_attempts.get(frame, []),
             "events": sorted(game_events.get(frame, ()), key=lambda event: event["monotonic_ns"])}
            for frame in sorted(all_game_ids)
            if frame in game_attempts
                    or any(start <= e["monotonic_ns"] <= end for e in game_events.get(frame, ()))]

    return result


def frametimeline_coverage(folder, processor, trace, pid, start, end):
    layer_path = folder / "layer.txt"
    layer = layer_path.read_text().strip() if layer_path.exists() else ""
    layer = layer.replace("'", "''")

    try:
        (row,) = query(processor, trace, f"""
            SELECT COUNT(*) AS process_records,
                   COUNT(CASE WHEN a.layer_name = '{layer}' THEN 1 END) AS exact_layer_records
            FROM actual_frame_timeline_slice a JOIN process p USING (upid)
            WHERE p.pid = {pid} AND a.dur >= 0 AND a.ts <= {end} AND a.ts+a.dur >= {start}
        """)
    except ValueError:
        # Older trace processors may not expose FrameTimeline's standard table.
        return None

    return {column: int(value) for column, value in row.items()}


def measure(folder, processor, render_tid=None, prefer_swappy=False):
    presented, period, presentation = presentation_window(folder)
    seconds = (presented[-1] - presented[0]) / SECOND
    pid = int((folder / "pid.txt").read_text().strip())
    trace = folder / "frames.pftrace"
    clocks = query(processor, trace, """
        SELECT ts - clock_value AS offset, start_ts, end_ts FROM clock_snapshot, trace_bounds
        WHERE clock_name = 'MONOTONIC' ORDER BY ts
    """)
    offsets = [int(row["offset"]) for row in clocks]

    if not offsets or max(offsets) - min(offsets) > 20_000:
        raise ValueError("cannot align MONOTONIC with trace time across this recording")

    offset = int(statistics.median(offsets))
    start, end = presented[0] + offset, presented[-1] + offset

    if start < int(clocks[0]["start_ts"]) or end > int(clocks[0]["end_ts"]):
        raise ValueError("Perfetto does not cover the full presentation window")

    # Drivers may nest both EGL entry points and BufferQueue trace scopes.
    rows = query(processor, trace, f"""
        WITH game AS (
            SELECT s.id, s.name, s.ts, s.dur, t.tid, t.utid FROM slice s
            JOIN thread_track tt ON tt.id = s.track_id
            JOIN thread t USING (utid) JOIN process p USING (upid)
            WHERE p.pid = {pid}
              AND (
                  (s.name IN ({SWAPS}) AND s.dur >= 0 AND s.ts <= {end} AND s.ts+s.dur >= {start})
                  OR (s.name = 'queueBuffer' AND s.dur >= 0)
                  OR (s.name GLOB 'BAMBOO_F* *' AND s.name NOT GLOB 'BAMBOO_FHOST_*')
                  OR (s.name GLOB 'BAMBOO_FHOST_*' AND s.dur >= 0 AND s.ts <= {end}
                      AND s.ts+s.dur >= {start})
              )
        ),
        host_threads AS (
            SELECT DISTINCT utid, tid FROM game WHERE name GLOB 'BAMBOO_FHOST_SWAP *'
        )
        SELECT 'render' AS kind, g.tid, g.ts AS stamp, EXISTS (
            SELECT 1 FROM ancestor_slice(g.id) a
            WHERE a.name = 'Bamboo Swappy swap' OR a.name GLOB '*SwappyGL::swap(*'
        ) AS via_swappy, '' AS name, NULL AS slice_id, NULL AS end_stamp, NULL AS host_id
        FROM game g
        WHERE g.name IN ({SWAPS}) AND g.ts >= {start}
          AND NOT EXISTS (SELECT 1 FROM ancestor_slice(g.id) a WHERE a.name IN ({SWAPS}))
        UNION ALL
        SELECT 'submit', g.tid, g.ts+g.dur, 0, '', NULL, NULL, NULL FROM game g
        WHERE g.name = 'queueBuffer' AND g.ts+g.dur > {start} AND g.ts+g.dur <= {end}
          AND EXISTS (SELECT 1 FROM ancestor_slice(g.id) a WHERE a.name IN ({SWAPS}))
          AND NOT EXISTS (SELECT 1 FROM ancestor_slice(g.id) a WHERE a.name = 'queueBuffer')
        UNION ALL
        SELECT 'frame-marker', g.tid, g.ts, 0, g.name, NULL, NULL,
            CASE WHEN g.name GLOB 'BAMBOO_FSWAP *' THEN (
                SELECT a.id FROM ancestor_slice(g.id) a
                WHERE a.name GLOB 'BAMBOO_FHOST_SWAP *' ORDER BY a.depth DESC LIMIT 1)
            END
        FROM game g WHERE g.name GLOB 'BAMBOO_F* *'
          AND g.name NOT GLOB 'BAMBOO_FHOST_*' AND g.name NOT GLOB 'BAMBOO_FGAME *'
        UNION ALL
        SELECT 'frame-queue', g.tid, g.ts+g.dur, 0,
               (SELECT a.name FROM ancestor_slice(g.id) a
                WHERE a.name GLOB 'BAMBOO_FSWAP *' ORDER BY a.depth DESC LIMIT 1),
               NULL, NULL, NULL
        FROM game g
        WHERE g.name = 'queueBuffer'
          AND EXISTS (SELECT 1 FROM ancestor_slice(g.id) a WHERE a.name GLOB 'BAMBOO_FSWAP *')
          AND NOT EXISTS (SELECT 1 FROM ancestor_slice(g.id) a WHERE a.name = 'queueBuffer')
        UNION ALL
        SELECT 'host-scope', g.tid, g.ts, 0, g.name, g.id, g.ts+g.dur,
               (SELECT a.id FROM ancestor_slice(g.id) a
                WHERE a.name GLOB 'BAMBOO_FHOST_SWAP *' ORDER BY a.depth DESC LIMIT 1)
        FROM game g
        WHERE g.name GLOB 'BAMBOO_FHOST_*' AND g.dur >= 0 AND g.ts <= {end}
          AND g.ts+g.dur >= {start}
        UNION ALL
        SELECT 'game-mark', g.tid, g.ts, 0, g.name, NULL, NULL, NULL FROM game g
        WHERE g.name GLOB 'BAMBOO_FGAME *'
        UNION ALL
        SELECT 'host-state', h.tid, t.ts, 0, t.state, NULL, t.ts+t.dur, NULL
        FROM host_threads h JOIN thread_state t USING (utid)
        WHERE t.dur > 0 AND t.ts < {end} AND t.ts+t.dur > {start}
        ORDER BY stamp
    """)
    tids = {int(row["tid"]) for row in rows if row["kind"] == "render"}

    if not tids:
        tids = {int(row["tid"]) for row in rows if FRAME_SWAP.fullmatch(row["name"])}

    if not tids:
        tids = {int(row["tid"]) for row in rows if HOST_SWAP.fullmatch(row["name"])}

    if prefer_swappy and render_tid is None and len(tids) > 1:
        swappy_tids = {int(row["tid"]) for row in rows if int(row["via_swappy"])}
        if len(swappy_tids) == 1:
            (render_tid,) = swappy_tids

    if render_tid is None and len(tids) > 1:
        raise ValueError(f"multiple EGL threads {sorted(tids)}; specify the game --render-tid")

    if render_tid is not None and render_tid not in tids:
        raise ValueError(f"render TID {render_tid} did not swap in this window")

    tid = render_tid if render_tid is not None else next(iter(tids), None)
    rows = [row for row in rows if int(row["tid"]) == tid]
    renders = [int(row["stamp"]) for row in rows if row["kind"] == "render"]
    swappy_swaps = sum(int(row["via_swappy"]) for row in rows if row["kind"] == "render")
    queues = sum(row["kind"] == "submit" for row in rows)
    average, low, tail_count = render_rates(renders)
    result = {
        "round": folder.name, "pid": pid, "tid": tid, "window_s": seconds,
        "window_monotonic_ns": [presented[0], presented[-1]], "window_boot_ns": [start, end],
        "average_fps": average, "one_percent_low_fps": low,
        "submit_fps": queues / seconds if queues else None,
        "display_fps": (len(presented) - 1) / seconds,
        "egl_swap_calls": len(renders), "egl_swaps_in_swappy": swappy_swaps,
        "render_intervals": max(0, len(renders) - 1), "tail_intervals": tail_count,
        "queue_completions": queues, "present_intervals": len(presented) - 1,
    }
    markers = [row for row in rows if row["kind"] in ("frame-marker", "frame-queue")]
    target_vblanks = presentation.get("cadence_target_vblanks")

    if target_vblanks is not None and (type(target_vblanks) is not int or target_vblanks < 1):
        raise ValueError("cadence_target_vblanks must be a positive integer")

    if markers or presentation.get("frame_timeline") or target_vblanks is not None:
        timeline = summarize_frame_timeline(markers, presented, period, offset, target_vblanks)
        if presentation.get("frame_timeline"):
            timeline["perfetto_frametimeline_coverage"] = frametimeline_coverage(
                folder, processor, trace, pid, start, end)
        result["frame_timeline"] = timeline

    native_frames = result.get("frame_timeline", {}).get("frames", [])
    host = summarize_host_timeline(rows, native_frames, presented[0], presented[-1], offset)

    if host:
        result["host_frame_timeline"] = host

    layer_path = folder / "layer.txt"
    if layer_path.is_file() and (layer := layer_path.read_text().strip()):
        generations = sorted({frame["surface_generation"]
                              for frame in result.get("frame_timeline", {}).get("frames", [])})
        result["buffer_queue"] = measure_buffer_queue(
            processor, trace, pid, layer, start, end, offset, generations)

    return result


def markdown(rows):
    lines = ["| 轮次 | 窗口（秒） | 平均 FPS | 1% low FPS | 提交 FPS | 显示 FPS |",
             "|---|---:|---:|---:|---:|---:|"]

    for row in rows:
        cells = [row["round"].replace("|", "\\|")]
        for key in ("window_s", "average_fps", "one_percent_low_fps", "submit_fps", "display_fps"):
            cells.append("—" if row[key] is None else f"{row[key]:.2f}")
        lines.append("| " + " | ".join(cells) + " |")

    timelines = [row for row in rows if "frame_timeline" in row]
    if timelines:
        lines.extend([
            "", "## 呈现时间关联", "",
            "| 轮次 | 采集来源 | 交换成功 / 已知结果 | 关联入队 | EGL 实际呈现 | 上屏目标迟到 | 间隔 ≥ 2 刷新周期 | 超过参考周期的间隔 |",
            "|---|---|---:|---:|---:|---:|---:|---:|",
        ])

        for row in timelines:
            timeline = row["frame_timeline"]
            summary = timeline["summary"]
            swap_results = summary["swap_successes"] + summary["swap_failures"]
            target = summary["explicit_present_target"]
            target_misses = (
                f'{target["late_frames"]}/{target["comparable_frames"]}'
                if target["comparable_frames"] else "—")
            cadence_info = timeline["cadence"]
            long_intervals = (
                f'{cadence_info["intervals_above_target"]}/{cadence_info["present_intervals"]}'
                if "target_vblanks" in cadence_info else "—"
            )
            repeated_intervals = (
                f'{cadence_info["intervals_at_least_two_vblanks"]}'
                f'/{cadence_info["present_intervals"]}'
                if "intervals_at_least_two_vblanks" in cadence_info else "—"
            )
            source = ("EGL 逐帧" if summary["source"] == "egl_frame_timestamps"
                      else "SurfaceFlinger 汇总")
            actual = summary["timestamp_states"]["display_present"].get("observed", 0)
            cells = [
                row["round"].replace("|", "\\|"), source,
                f'{summary["swap_successes"]}/{swap_results}' if swap_results else "—",
                str(summary["queue_buffer_completions_correlated"]) if summary["swap_attempts"]
                        else "—",
                str(actual) if actual else "—", target_misses, repeated_intervals, long_intervals,
            ]

            lines.append("| " + " | ".join(cells) + " |")

        if any("queue_completion_to_latch_ns" in row["frame_timeline"]["summary"]
               for row in timelines):
            lines.extend([
                "", "## 入队完成后的呈现延迟", "",
                "| 轮次 | 入队完成到合成取帧 P50 / P95（ms） | 取帧样本 / "
                "关联入队 | 入队完成到上屏 P50 / P95（ms） | 上屏样本 / 关联入队 |",
                "|---|---:|---:|---:|---:|",
            ])

            for row in timelines:
                summary = row["frame_timeline"]["summary"]
                cells = [row["round"].replace("|", "\\|")]

                for key in ("queue_completion_to_latch_ns", "queue_completion_to_present_ns"):
                    metric = summary.get(key, {})
                    cells.extend([
                        f'{metric["median"] / 1_000_000:.2f} / {metric["p95"] / 1_000_000:.2f}'
                        if metric.get("samples") else "—",
                        f'{metric["samples"]}/{metric["eligible_frames"]}'
                                if metric.get("eligible_frames") else "—",
                    ])

                lines.append("| " + " | ".join(cells) + " |")

    hosts = [row for row in rows if "host_frame_timeline" in row]
    if hosts:
        lines.extend([
            "", "## GLFW 帧上下文", "",
            "| 轮次 | GLFW 交换 | 关联原生交换 | Surface 换代丢帧 | 事件分发区间 | 事件等待区间 |",
            "|---|---:|---:|---:|---:|---:|",
        ])

        for row in hosts:
            host = row["host_frame_timeline"]
            attempts = host["attempts"]
            counts = Counter(scope["event"] for scope in host["scopes"])
            linked = sum(bool(attempt["native_attempts"]) for attempt in attempts)
            discarded = sum(attempt["result"] == "discarded" for attempt in attempts)
            label = row["round"].replace("|", "\\|")

            lines.append(f"| {label} | {len(attempts)} | {linked} | {discarded} "
                         f"| {counts['poll']} | {counts['wait']} |")

    game_lifecycles = [row for row in hosts if row["host_frame_timeline"].get("game_frames")]
    if game_lifecycles:
        lines.extend([
            "", "## Minecraft 帧生命周期", "",
            "| 轮次 | 游戏帧起点 | 关联 GLFW 的游戏帧 | 观测到有效 FPS 上限 | 观测到 MobileGL Present |",
            "|---|---:|---:|---:|---:|",
        ])

        for row in game_lifecycles:
            host = row["host_frame_timeline"]
            phases = [{event["phase"] for event in frame["events"]}
                      for frame in host["game_frames"]]
            starts = sum("tick_begin" in phaseset for phaseset in phases)
            caps = sum("fps_limit" in phaseset for phaseset in phases)
            linked = sum(bool(frame["host_attempt_ids"]) for frame in host["game_frames"])
            present = sum(scope["event"] == "mgl_present" for scope in host["scopes"])
            label = row["round"].replace("|", "\\|")

            lines.append(f"| {label} | {starts} | {linked} | {caps} | {present} |")

    queues = [row for row in rows if "buffer_queue" in row]
    if queues:
        lines.extend([
            "", "## 窗口缓冲区占用", "",
            "| 轮次 | 计数轨道 | 窗口覆盖 | 时间加权平均 | P95 | ≥ 2 个缓冲区的时间占比 |",
            "|---|---|---:|---:|---:|---:|",
        ])

        for row in queues:
            for label, key in (
                ("窗口 BLAST", "window_blast_occupancy"),
                ("SurfaceFlinger BufferTX", "surfaceflinger_buffer_transactions"),
            ):
                track = row["buffer_queue"][key]
                cells = [row["round"].replace("|", "\\|"), label]

                if "covered_ns" in track:
                    cells.extend([f'{track["coverage_ratio"]:.1%}', f'{track["mean_buffers"]:.2f}',
                                  str(track["p95_buffers"]), f'{track["at_least_two_ratio"]:.1%}'])
                else:
                    status = {
                        "ambiguous_tracks": "多个候选轨道",
                        "ambiguous_surface_generations": "窗口内 Surface 换代",
                        "invalid_counter": "无效计数",
                        "unavailable": "缺少计数",
                    }
                    cells.extend([status[track["state"]], "—", "—", "—"])

                lines.append("| " + " | ".join(cells) + " |")

    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rounds", type=Path, nargs="+")
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    parser.add_argument("--render-tid", type=int,
                        help="game EGL thread, if the process uses several")
    parser.add_argument("--json", action="store_true",
                        help="include sample counts and clock windows")
    args = parser.parse_args()
    rows = []

    for folder in args.rounds:
        try:
            rows.append(measure(folder, args.trace_processor, args.render_tid))
        except (OSError, ValueError, KeyError) as exc:
            sys.exit(f"{folder}: {exc}")

    print(json.dumps(rows, indent=2, ensure_ascii=False) if args.json else markdown(rows))


if __name__ == "__main__":
    main()
