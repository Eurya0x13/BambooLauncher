#!/usr/bin/env python3
"""Export the provenance of each observed Android game frame."""

import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
from statistics import median

from android_frame_report import FRAME_SWAP, FRAME_TIMESTAMP, presentation_window, query
from android_frame_schedule_replay import replay, trace_inputs


WORK_SAMPLE = re.compile(r"BAMBOO_FWORK c=(\d+)")
WORK_SCOPE = re.compile(r"BAMBOO_MGL_([A-Z_]+)")
# A waiter return is an upper bound on signal time.
SWAPPY_WAIT_SATISFIED = 0x30F6


def frame_key(frame):
    return tuple(frame[field] for field in (
        "surface_generation", "surface_binding", "submission_sequence"))


def number(value):
    return None if value in (None, "", "[NULL]") else int(value)


def observations(folder, processor, rates):
    offset = rates["window_boot_ns"][0] - rates["window_monotonic_ns"][0]

    return query(processor, folder / "frames.pftrace", f"""
        SELECT s.id AS slice_id, s.name, t.tid, s.ts - {offset} AS start, s.dur
        FROM slice s JOIN thread_track tt ON tt.id = s.track_id JOIN thread t USING (utid)
        JOIN process p USING (upid)
        WHERE p.pid = {int(rates["pid"])} AND s.dur >= 0 AND (
            s.name GLOB 'BAMBOO_MGL_*' OR s.name GLOB 'BAMBOO_FWORK *'
            OR s.name GLOB 'BAMBOO_FTS *' OR s.name GLOB 'BAMBOO_FSWAP *'
            OR s.name GLOB 'BF_MISS *' OR s.name GLOB 'BF_READY *'
        ) ORDER BY s.ts, s.id
    """)


def game_work(rows, game_frames, window=None):
    samples = set()
    spans = defaultdict(list)

    for row in rows:
        tid = int(row["tid"])
        if match := WORK_SAMPLE.fullmatch(row["name"]):
            samples.add((tid, int(match[1])))
        elif match := WORK_SCOPE.fullmatch(row["name"]):
            start = int(row["start"])
            spans[tid].append({
                "slice_id": int(row["slice_id"]), "thread_id": tid, "role": match[1].lower(),
                "start_ns": start, "end_ns": start + int(row["dur"]),
            })

    starts = defaultdict(list)
    for frame in game_frames:
        key = frame["tid"], frame["id"]
        if key not in samples:
            continue

        begin = [e["monotonic_ns"] for e in frame["events"] if e["phase"] == "tick_begin"]
        end = [e["monotonic_ns"] for e in frame["events"] if e["phase"] == "tick_end"]

        if len(begin) == len(end) == 1 and begin[0] < end[0]:
            starts[key[0]].append((begin[0], end[0], key))

    linked = defaultdict(list)
    unlinked = omitted = 0

    for tid, scopes in spans.items():
        intervals = sorted(starts[tid])
        lefts = [left for left, _, _ in intervals]

        for scope in scopes:
            i = bisect_right(lefts, scope["start_ns"]) - 1
            if (i < 0 or scope["end_ns"] > intervals[i][1]
                    or (i > 0 and intervals[i-1][1] > intervals[i][0])
                    or (i+1 < len(intervals) and intervals[i][1] > intervals[i+1][0])):
                if window and (scope["end_ns"] < window[0] or scope["start_ns"] > window[1]):
                    omitted += 1
                else:
                    unlinked += 1
                continue

            linked[intervals[i][2]].append(scope)

    return samples, linked, unlinked, omitted


def timeline_markers(rows):
    known_at = defaultdict(list)
    swap_slices = defaultdict(list)
    physical_frames = defaultdict(set)
    waits = defaultdict(list)
    misses = defaultdict(list)

    for row in rows:
        name = row["name"]
        stamp, tid = int(row["start"]), int(row["tid"])

        if match := FRAME_TIMESTAMP.fullmatch(name):
            known_at[(*map(int, match.groups()[:3]), match[4])].append((stamp, tid, int(match[5])))
        elif match := FRAME_SWAP.fullmatch(name):
            key = tuple(map(int, match.groups()[:3]))
            swap_slices[key].append(int(row["slice_id"]))
            if match[4] != "-":
                physical_frames[int(match[4])].add(key)
        elif name.startswith("BF_READY "):
            frame_id, result, returned = map(int, name.split()[1:])
            waits[frame_id].append((stamp, tid, result, returned))
        elif name.startswith("BF_MISS "):
            frame_id, previous, checked, _ = map(int, name.split()[1:])
            misses[frame_id].append((tid, previous, checked))

    return known_at, swap_slices, physical_frames, waits, misses


def swappy_wait(frame, render_tid, bindings, egl_occurrences, waits, misses):
    """Only associate explicit Swappy fence keys and unambiguous EGL IDs."""
    eid = frame["egl_frame_id"]
    checks = [c for c in misses.get(eid, ())
              if c[0] == render_tid and c[2] <= frame["swap_begin_monotonic_ns"]]

    if not checks:
        return {"status": "no_observed_check"}

    if len(bindings) != 1 or egl_occurrences[eid] != 1 or len({c[1] for c in checks}) != 1:
        return {"status": "ambiguous_egl_binding"}

    _, previous, checked = min(checks, key=lambda row: row[2])
    results = waits.get(previous, ())

    if egl_occurrences[previous] != 1 or len(results) != 1 or previous == eid:
        return {"status": "unmatched_fence", "previous_fence_egl_frame_id": previous}

    observed, waiter_tid, result, returned = results[0]

    return {
        "status": "wait_return_observed" if result == SWAPPY_WAIT_SATISFIED
                else "wait_without_signal",
        "source": "Swappy eglClientWaitSyncKHR",
        "previous_fence_egl_frame_id": previous, "checked_on_thread_id": render_tid,
        "first_check_ns": checked,
        "waiter_thread_id": waiter_tid, "wait_return_ns": returned, "visible_in_trace_ns": observed,
        "result": result,
    }


def gpu_evidence(folder, processor, rates):
    trace = folder / "frames.pftrace"
    start, end = rates["window_boot_ns"]
    offset = start - rates["window_monotonic_ns"][0]
    rows = query(processor, trace, f"""
        SELECT cpu.id AS cpu_id, gpu.id AS gpu_id, gpu.ts - {offset} AS start,
               gpu.dur, gpu.submission_id, gpu.hw_queue_id
        FROM flow f JOIN slice cpu ON cpu.id = f.slice_out JOIN gpu_slice gpu ON gpu.id = f.slice_in
        JOIN thread_track tt ON tt.id = cpu.track_id JOIN thread t USING (utid)
        JOIN process p USING (upid)
        WHERE p.pid = {int(rates["pid"])} AND gpu.upid = p.upid
          AND gpu.ts < {end} AND gpu.ts+gpu.dur >= {start}
          AND (cpu.name GLOB 'BAMBOO_MGL_DRIVER_*' OR cpu.name GLOB 'BAMBOO_FSWAP *')
          AND gpu.dur >= 0
    """)
    (coverage,) = query(processor, trace, f"""
        SELECT count(*) AS game_job_count, count(CASE WHEN gpu.submission_id > 0 THEN 1 END)
               AS jobs_with_driver_submission_id
        FROM gpu_slice gpu JOIN process p USING (upid)
        WHERE p.pid = {int(rates["pid"])} AND gpu.ts < {end} AND gpu.ts+gpu.dur >= {start}
    """)

    return rows, {name: int(value) for name, value in coverage.items()}


def unique_gpu_links(rows, owner):
    cpu_ends_by_gpu = defaultdict(set)
    jobs = {}

    for row in rows:
        gpu = int(row["gpu_id"])
        cpu_ends_by_gpu[gpu].add(int(row["cpu_id"]))
        jobs[gpu] = row

    by_frame = defaultdict(list)
    for gpu, producer_ids in cpu_ends_by_gpu.items():
        keys = {owner.get(i) for i in producer_ids}
        if len(keys) != 1 or None in keys:
            continue

        key, = keys
        row = jobs[gpu]
        begin = int(row["start"])

        by_frame[key].append({
            "source": "Perfetto flow from CPU submission scope",
            "gpu_slice_id": gpu, "cpu_slice_ids": sorted(producer_ids),
            "driver_submission_id": number(row["submission_id"]),
            "hardware_queue_id": number(row["hw_queue_id"]),
            "start_ns": begin, "end_ns": begin+int(row["dur"]),
        })

    return by_frame


def stamp_event(data, marks, key, token):
    value = data.get("monotonic_ns")
    source = marks.get((*key, token), ())
    emissions = [(stamp, tid) for stamp, tid, raw in source
                 if raw == value and stamp >= value] if value is not None else []
    observed, tid = min(emissions) if emissions else (None, None)

    return {**data, "source": "eglGetFrameTimestampsANDROID",
            "first_visible_ns": observed, "observer_thread_id": tid}


def build_context(folder, processor):
    rates, = json.loads((folder / "rates.json").read_text())
    displayed, period, _ = presentation_window(folder)
    gap_for_present = {
        right: (right-left+period//2)//period for left, right in zip(displayed, displayed[1:])}
    host = rates.get("host_frame_timeline") or {}
    attempts = {a["id"]: a for a in host.get("attempts", ())}
    game = {(f["tid"], f["id"]): f["events"] for f in host.get("game_frames", ())}
    present_scopes = defaultdict(list)

    for scope in host.get("scopes", ()):
        if scope["event"] == "mgl_present":
            present_scopes[scope["host_attempt_id"]].append(scope)

    frames = rates["frame_timeline"]["frames"]
    intervals = {i: a["swap_interval_request"] for i, a in attempts.items()}
    plans, candidates = trace_inputs(folder, processor, rates)
    predictions = replay(frames, intervals, plans, candidates, period, 1, 0)["decisions"]
    rows = observations(folder, processor, rates)
    samples, work, unattributed, outside_window = game_work(
        rows, host.get("game_frames", ()), rates["window_monotonic_ns"])
    marks, swap_slices, physical_frames, waiter, misses = timeline_markers(rows)
    gpu, gpu_summary = gpu_evidence(folder, processor, rates)
    bindings = {key[:2] for key in swap_slices}
    egl_occurrences = Counter({eid: len(keys) for eid, keys in physical_frames.items()})
    game_swap_counts = Counter((a["tid"], a["game_frame_id"])
                               for f in frames if (a := attempts.get(f.get("host_attempt_id"))))
    outputs = []
    owner = {}

    for f, prediction in zip(frames, predictions, strict=True):
        key = frame_key(f)
        a = attempts.get(f.get("host_attempt_id"), {})
        game_key = (a.get("tid"), a.get("game_frame_id"))

        # A game frame can contain more than one native attempt. In that case
        # the game-level scopes remain contextual, but can't identify a GPU submit.
        one_swap = len(a.get("native_attempts", ())) == 1 and game_swap_counts[game_key] == 1
        linked = work.get(game_key, ())

        for sid in swap_slices.get(key, ()):
            owner[sid] = key

        if one_swap:
            for span in linked:
                owner[span["slice_id"]] = key

        stamps = f["timestamps"]
        present = stamps["display_present"]["monotonic_ns"]
        queue = f["queue_buffer_complete_monotonic_ns"]
        scope = present_scopes.get(f.get("host_attempt_id"), ())
        present_work = {"status": "exact" if len(scope) == 1 else "ambiguous" if scope
                        else "unavailable", "scopes": scope}

        if len(scope) == 1 and one_swap:
            before, after = f["swap_begin_monotonic_ns"], f["swap_return_monotonic_ns"]
            entry, leave = scope[0]["start_monotonic_ns"], scope[0]["end_monotonic_ns"]
            if before is not None and after is not None and entry <= before <= after <= leave:
                present_work.update(before_native_swap_ns=before-entry,
                                    after_native_swap_ns=leave-after)

        outputs.append({
            "key": dict(zip(("surface_generation", "surface_binding", "submission_sequence"), key)),
            "egl_frame_id": f["egl_frame_id"], "render_thread_id": rates["tid"],
            "game_frame_id": a.get("game_frame_id"), "host_attempt_id": f.get("host_attempt_id"),
            "game_events": game.get(game_key, ()),
            "mobilegl_work": {"status": ("observed" if linked else "sampled_without_scopes")
                             if game_key in samples
                             else "not_sampled", "scope": "game_frame", "spans": linked},
            "mobilegl_present": present_work,
            "swap": {"start_ns": f["swap_begin_monotonic_ns"],
                     "end_ns": f["swap_return_monotonic_ns"],
                     "ok": f["swap_succeeded"], "queue_end_ns": queue,
                     "queue_count": f["queue_buffer_completions"]},
            "current_buffer_rendering_complete": stamp_event(
                stamps["rendering_complete"], marks, key, "gpu"),
            "buffer_reads_done": stamp_event(
                stamps.get("buffer_reads_done", {"status": "unavailable"}), marks, key,
                "reads_done"),
            "buffer_dequeue_ready": stamp_event(
                stamps.get("buffer_dequeue_ready", {"status": "unavailable"}), marks, key,
                "dequeue_ready"),
            "previous_swappy_fence": swappy_wait(
                f, rates["tid"], bindings, egl_occurrences, waiter, misses),
            "predicted_present": {**prediction, "scope": "candidate", "bound_vsync_id": None},
            "actual_present": {"ns": present,
                               "exact_game_layer_match": f["surfaceflinger_exact_present_match"],
                               "gap_vblanks": gap_for_present.get(present)
                               if f["surfaceflinger_exact_present_match"] else None},
        })

    linked_gpu = unique_gpu_links(gpu, owner)
    for out in outputs:
        key = tuple(out["key"].values())
        jobs = linked_gpu.get(key, [])
        out["gpu_execution"] = {
            "status": "exact_flow" if jobs else "unmatched" if gpu_summary["game_job_count"]
                    else "unavailable",
            "jobs": jobs,
        }

    counts = {
        field: Counter(out[field]["status"] for out in outputs)
        for field in ("mobilegl_work", "mobilegl_present", "current_buffer_rendering_complete",
                      "buffer_reads_done", "buffer_dequeue_ready", "previous_swappy_fence",
                      "gpu_execution")
    }
    durations = defaultdict(lambda: defaultdict(list))

    for out in outputs:
        gap = out["actual_present"]["gap_vblanks"]
        if gap is None or gap < 1:
            continue

        group = "one_refresh" if gap == 1 else "more_than_one_refresh"
        tick = next((e["monotonic_ns"] for e in out["game_events"]
                     if e["phase"] == "tick_begin"), None)
        swap, queue, present = (out["swap"]["start_ns"], out["swap"]["queue_end_ns"],
                                out["actual_present"]["ns"])

        for field, start, end in (("tick_to_native_swap", tick, swap),
                                  ("native_swap_to_queue", swap, queue),
                                  ("queue_to_present", queue, present)):
            if start is not None and end is not None and end >= start:
                durations[group][field].append(end-start)

    return {
        "frames": outputs, "counts": counts, "unattributed_work_scopes": unattributed,
        "work_scopes_outside_measurement_window": outside_window,
        "gpu_track_coverage": gpu_summary, "physical_period_ns": period,
        "phase_times_ms": {group: {phase: {"samples": len(values), "p50_ms": median(values)/1e6,
                                         "p95_ms": sorted(values)[(95*len(values)+99)//100-1]/1e6}
                                  for phase, values in phases.items()}
                                          for group, phases in durations.items()},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    args = parser.parse_args()
    print(json.dumps(build_context(args.run, args.trace_processor), ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
