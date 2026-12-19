#!/usr/bin/env python3
"""Reconcile an upstream Swappy fence trace with EGL frame IDs and actual game-layer presents."""
import argparse
from bisect import bisect_left, bisect_right
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
from statistics import median

from android_frame_report import presentation_window, query, render_rates

EGL_CONDITION_SATISFIED_KHR = 0x30F6
EGL_SIGNALED_KHR = 0x30F2
EGL_UNSIGNALED_KHR = 0x30F3
MS = 1_000_000


def trace_events(folder, processor, rates):
    offset = rates["window_boot_ns"][0] - rates["window_monotonic_ns"][0]
    rows = query(processor, folder / "frames.pftrace", f"""
        SELECT s.name, s.ts - {offset} AS mono, s.dur
        FROM slice s JOIN thread_track t ON t.id = s.track_id
        JOIN thread USING (utid) JOIN process USING (upid)
        WHERE pid = {int(rates['pid'])} AND s.dur >= 0 AND (
            s.name GLOB 'BF_*' OR s.name IN ('Swappy: GPU frame time', 'lastFrameIncomplete')
            OR s.name GLOB '*SwappyCommon::waitUntil(*'
        ) ORDER BY s.ts
    """)
    events = defaultdict(list)

    for row in rows:
        name = row["name"]
        start = int(row["mono"])
        end = start + int(row["dur"])

        if name.startswith("BF_"):
            kind, *values = name.split()
            events[kind].append((start, *map(int, values)))
        elif name == "Swappy: GPU frame time":
            events["worker"].append((start, end))
        elif name == "lastFrameIncomplete":
            events["failed"].append((start, end))
        else:
            events["wait"].append((start, end))

    return events


def by_frame(rows):
    result = {}
    for timestamp, frame_id, *values in rows:
        if frame_id in result:
            raise ValueError("reused frame ID; analyze one continuous surface binding at a time")
        result[frame_id] = (timestamp, *values)

    return result


def original_slot(row, predictions, predicted_times):
    # EGL describes the NEXT compositor cycle at sample time. Project its grid to
    # the first expected present strictly after the unadjusted Swappy timestamp.
    # Cross-check that slot against a Choreographer prediction issued before the miss.
    deadline = row["next_composition_ns"]
    period = row["composition_interval_ns"]
    latency = row["composition_to_present_ns"]
    target = row["original_target_ns"]

    if min(deadline, period, latency, target) <= 0:
        return

    cycles = (target - deadline - latency) // period + 1
    deadline += cycles * period
    present = deadline + latency
    row.update(egl_slot_present_ns=present, egl_slot_deadline_ns=deadline)
    tolerance = min(MS, period // 8)
    left = bisect_left(predicted_times, present - tolerance)
    right = bisect_right(predicted_times, present + tolerance)
    candidates = [p for p in predictions[left:right]
                  if p[3] <= row["first_check_ns"] and target < p[0] <= target + period
                  and abs(p[1] - deadline) <= tolerance]

    if not candidates:
        return

    # Multiple callbacks may independently predict this slot. Keep the last
    # already available prediction. The token identifies a candidate, not a vote.
    expected, app_deadline, token, issued = max(candidates, key=lambda p: p[3])
    row.update(vsync_prediction_ns=issued, vsync_token=token, expected_present_ns=expected,
               app_deadline_ns=app_deadline, deadline_ns=min(deadline, app_deadline))

    # Use half a refresh of separation so the neighboring displayed frame
    # cannot be misclassified as an empty opportunity due to panel phase noise.
    vacant = (row["previous_present_ns"] + period // 2 < expected
              < row["actual_present_ns"] - period // 2)
    row["missed_original_slot"] = vacant

    if not vacant:
        return

    limit = row["deadline_ns"]
    row["worker_before_cutoff"] = row["worker_return_ns"] <= limit
    row["queued_by_cutoff"] = row["queue_ns"] <= limit
    row["acquire_ready_by_cutoff"] = row["acquire_ns"] <= limit
    row["ready_and_queued"] = row["queued_by_cutoff"] and row["acquire_ready_by_cutoff"]
    sent = row["sent_target_ns"]
    row["request_excludes_slot"] = sent is not None and sent >= expected

    # Counterfactual sensitivity only: retain the SAME observed post-wait cost
    # and current acquire timestamp. Earlier submission may change both.
    early_queue = row["worker_return_ns"] + row["queue_ns"] - row["last_retry_ns"]
    row["modeled_queue_ns"] = early_queue
    row["modeled_slack_ns"] = limit - max(early_queue, row["acquire_ns"])


def analyze(folder, processor):
    rates, = json.loads((folder / "rates.json").read_text())
    frames = rates["frame_timeline"]["frames"]

    if len({(f["surface_generation"], f["surface_binding"]) for f in frames}) != 1:
        raise ValueError("expected one surface generation/binding")

    stamps, period, _ = presentation_window(folder)
    previous_present = dict(zip(stamps[1:], stamps))
    indexed = {f["egl_frame_id"]: f for f in frames if f.get("egl_frame_id") is not None}
    events = trace_events(folder, processor, rates)

    if not events["BF_PLAN"] or not events["BF_READY"]:
        raise ValueError("missing fence observation markers")

    plans = by_frame(events["BF_PLAN"])
    ready = by_frame(events["BF_READY"])
    status = by_frame(events["BF_STATUS"])
    miss = defaultdict(list)

    for _, fid, prev, ts, depth in events["BF_MISS"]:
        miss[fid].append((prev, ts, depth))

    predictions = sorted(
        (expected, deadline, token, issued)
        for issued, token, expected, deadline in events["BF_VSYNC"] + events["BF_OPTION"]
        if token >= 0)
    pred_times = [p[0] for p in predictions]
    worker, waits, failed = (events[key] for key in ("worker", "wait", "failed"))
    worker_ts, wait_ts, fail_ts = ([s for s, e in slices] for slices in (worker, waits, failed))
    counts = Counter(paired_long=0, paired_long_with_miss=0)
    checked_states = Counter()
    query_durations = []
    rows = []

    for fid, f in indexed.items():
        prev = indexed.get(fid - 1)
        if not prev or prev["submission_sequence"] + 1 != f["submission_sequence"]:
            continue

        if not all(x.get("surfaceflinger_exact_present_match")
                   and x["queue_buffer_completions"] == 1 for x in (f, prev)):
            continue

        present, older = (v["timestamps"]["display_present"]["monotonic_ns"] for v in (f, prev))
        if previous_present.get(present) != older or (present - older + period // 2) // period < 2:
            continue

        counts["paired_long"] += 1

        if not miss[fid]:
            continue

        counts["paired_long_with_miss"] += 1
        prior_id, checked, depth = miss[fid][0]
        if prior_id != fid - 1 or prior_id not in ready or fid not in plans:
            continue

        mark, result, returned = ready[prior_id]
        i = bisect_right(worker_ts, mark) - 1

        if i < 0 or worker[i][1] < mark or result != EGL_CONDITION_SATISFIED_KHR:
            continue

        # Mirror the historic cohort: failed-check scope end to waiter scope
        # end, inside the first extra wait. Store the actual successful return too.
        retry_ends = []
        for previous_id, check_stamp, _ in miss[fid]:
            j = bisect_left(fail_ts, check_stamp)
            if j >= len(failed) or previous_id != prior_id:
                break

            failed_end = failed[j][1]
            k = bisect_left(wait_ts, failed_end)

            if k >= len(waits) or waits[k][1] > f["swap_begin_monotonic_ns"]:
                break

            retry_ends.append((failed_end, waits[k][1]))

        if len(retry_ends) != len(miss[fid]):
            continue

        first_fail, retry = retry_ends[0]
        if not (0 <= worker[i][1] - first_fail <= MS and worker[i][1] < retry):
            continue

        snap, target, next_comp, interval, latency = plans[fid]
        acquire = f["timestamps"]["rendering_complete"].get("monotonic_ns")

        if acquire is None:
            counts["cohort_missing_acquire"] += 1
            continue

        observation = status.get(fid)
        row = dict(frame_id=fid, previous_fence_frame_id=prior_id, fifo_depth=depth,
                   first_check_ns=checked, worker_return_ns=returned,
                   worker_scope_end_ns=worker[i][1],
                   first_retry_ns=retry, last_retry_ns=retry_ends[-1][1],
                   extra_ticks=len(retry_ends),
                   plan_sample_ns=snap, original_target_ns=target, next_composition_ns=next_comp,
                   composition_interval_ns=interval, composition_to_present_ns=latency,
                   queue_ns=f["queue_buffer_complete_monotonic_ns"], acquire_ns=acquire,
                   sent_target_ns=f.get("target_present_monotonic_ns"),
                   latch_ns=f["timestamps"]["composition_latch"].get("monotonic_ns"),
                   previous_present_ns=older, actual_present_ns=present)

        if observation and observation[1] == prior_id:
            _, _, state, begin, end = observation
            row["fence_state_at_query"] = {
                EGL_SIGNALED_KHR:"signaled", EGL_UNSIGNALED_KHR:"unsignaled"}.get(state,"unknown")
            row["state_query_start_ns"], row["state_query_end_ns"] = begin, end

            checked_states[row["fence_state_at_query"]] += 1
            query_durations.append(end - begin)

        original_slot(row, predictions, pred_times)
        rows.append(row)

    matched = [r for r in rows if "deadline_ns" in r]
    vacant = [r for r in matched if r["missed_original_slot"]]
    summary = dict(counts, cohort=len(rows), matched=len(matched), vacant=len(vacant),
                   ready_and_queued=sum(r["ready_and_queued"] for r in vacant),
                   ready_queued_and_deferred=sum(
                       r["ready_and_queued"] and r["request_excludes_slot"] for r in vacant),
                   worker_before_cutoff=sum(r["worker_before_cutoff"] for r in vacant),
                   modeled_fit=sum(r["modeled_slack_ns"]>=0 for r in vacant),
                   modeled_fit_with_1ms_margin=sum(r["modeled_slack_ns"]>=MS for r in vacant),
                   median_wait_after_worker_ms=(
                       median(r["first_retry_ns"]-r["worker_scope_end_ns"] for r in rows)/MS
                       if rows else None),
                   worker_returned_before_failed_check=sum(
                       r["worker_return_ns"] <= r["first_check_ns"] for r in rows),
                   fence_query_states=dict(checked_states),
                   fence_query_us_p50=median(query_durations)/1000 if query_durations else None,
                   display_1pct_low=render_rates(stamps)[1])

    return rows, summary


def export_evidence(folder, processor, destination):
    data, summary = analyze(folder, processor)
    columns = dict.fromkeys(key for row in data for key in row) or {"frame_id": None}

    with destination.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=columns)
        writer.writeheader()
        writer.writerows(data)

    return summary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("output_csv", type=Path)
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    args = parser.parse_args()
    print(json.dumps(export_evidence(args.run, args.trace_processor, args.output_csv), indent=2))
