"""Measure time between a confirmed Swappy fence-worker queue removal and a render-thread
recheck."""

import argparse
from bisect import bisect_right
from collections import Counter
import json
from pathlib import Path
from statistics import mean, median

from android_frame_report import FRAME_SWAP, presentation_window, query


def worker_residual(workers, ends, previous_swap, miss, wait_start, wait_end, swap):
    # The preceding successful pre-swap check left at most one pending fence.
    # The sole producer inserted exactly one more before this failed check (depth >=2).
    # A worker that took its item after the preceding native swap started therefore
    # cannot have popped that item before this check. Its scope ends after the pop.
    if not previous_swap < miss <= wait_start <= wait_end <= swap:
        return None

    i = bisect_right(ends, miss)
    if i < len(workers) and workers[i][0] < previous_swap:
        i += 1

    if i == len(workers) or workers[i][1] > wait_end:
        return None

    return wait_end - max(workers[i][1], wait_start)


def summarize(folder, processor):
    capture = json.loads((folder / "capture.json").read_text())
    if capture["trace_data_loss"] or capture["observed_backend_by_swap_trace"] != "swappy":
        raise ValueError("expected an intact Swappy trace")

    manifest = capture["build"]["frame_baseline"]
    if (manifest["baseline"] != "swappy-upstream" or manifest.get("fence_status")
            or manifest.get("fence_trace")):
        raise ValueError("this calculation uses the unmodified upstream FIFO predicate")

    rates, = json.loads((folder / "rates.json").read_text())
    frames = rates["frame_timeline"]["frames"]

    if (not frames or len(frames) != rates["egl_swap_calls"]
            or len(frames) != rates["egl_swaps_in_swappy"]):
        raise ValueError("expected one steady Swappy route")

    if len({(f["surface_generation"], f["surface_binding"]) for f in frames}) != 1:
        raise ValueError("expected one stable surface binding")

    trace = folder / "frames.pftrace"
    start, end = rates["window_boot_ns"]
    rows = query(processor, trace, f"""
        SELECT tt.utid, s.ts, s.dur FROM slice s JOIN thread_track tt ON tt.id=s.track_id
        JOIN thread t USING(utid) JOIN process p USING(upid) WHERE p.pid={int(rates["pid"])}
        AND s.name='Swappy: GPU frame time' AND s.dur>=0 ORDER BY s.ts
    """)
    workers = [(int(r["ts"]), int(r["ts"])+int(r["dur"])) for r in rows]

    if (len({r["utid"] for r in rows}) != 1
            or any(a[1] > b[0] for a, b in zip(workers, workers[1:]))):
        raise ValueError("expected one serial fence worker")

    ends = [done for _, done in workers]
    attempts = query(processor, trace, f"""
        WITH n AS (
            SELECT s.name, s.ts, (SELECT a.id FROM ancestor_slice(s.id) a
                WHERE a.name='Bamboo Swappy swap') AS outer_id
            FROM slice s JOIN thread_track tt ON tt.id=s.track_id JOIN thread t USING(utid)
            WHERE t.tid={int(rates["tid"])} AND s.name GLOB 'BAMBOO_FSWAP *'
              AND s.ts BETWEEN {start} AND {end}
        ) SELECT n.name, n.ts, (SELECT MAX(ts+dur) FROM descendant_slice(outer_id)
            WHERE name='lastFrameIncomplete' AND dur>=0) AS miss,
            (SELECT MAX(ts) FROM descendant_slice(outer_id)
             WHERE name GLOB '*SwappyCommon::waitUntil(*' AND dur>=0) AS wait_start,
            (SELECT MAX(ts+dur) FROM descendant_slice(outer_id)
             WHERE name GLOB '*SwappyCommon::waitUntil(*' AND dur>=0) AS wait_end
        FROM n WHERE outer_id IS NOT NULL
    """)
    stamps, period, _ = presentation_window(folder)
    preceding = dict(zip(stamps[1:], stamps))
    by_key = {(f["surface_generation"], f["surface_binding"], f["submission_sequence"]): f
              for f in frames}
    counts = Counter()
    residuals = []
    by_attempt = {tuple(map(int, FRAME_SWAP.fullmatch(r["name"]).groups()[:3])): r
                  for r in attempts}

    if len(by_attempt) != len(attempts):
        raise ValueError("duplicate native submission markers")

    for key, row in by_attempt.items():
        f = by_key.get(key)
        if (not f or not f.get("surfaceflinger_exact_present_match")
                or f["queue_buffer_completions"] != 1):
            continue

        stamp = f["timestamps"]["display_present"]["monotonic_ns"]
        prev_key = (*key[:2], key[2]-1)
        prev = by_key.get(prev_key)

        if stamp not in preceding or not prev or not prev.get("surfaceflinger_exact_present_match"):
            continue

        if preceding[stamp] != prev["timestamps"]["display_present"]["monotonic_ns"]:
            continue

        if (stamp - preceding[stamp] + period // 2) // period < 2:
            continue

        counts["long_display_intervals"] += 1

        if row["miss"] in (None, "[NULL]", ""):
            continue

        counts["with_incomplete_check"] += 1
        prior = by_attempt.get(prev_key)
        if not prior or any(
            v in (None, "[NULL]", "") for v in (prior["wait_end"], row["wait_start"])):
            continue

        if int(prior["wait_end"]) > int(prior["ts"]):
            continue

        residual = worker_residual(workers, ends, int(prior["ts"]),
                                   int(row["miss"]), int(row["wait_start"]),
                                   int(row["wait_end"]), int(row["ts"]))

        if residual is not None:
            residuals.append(residual/1e6)

    return {**counts, "confirmed_fifo_pop_in_final_retry": len(residuals),
            "residual_above_1ms": sum(v > 1 for v in residuals),
            "residual_mean_ms": mean(residuals) if residuals else None,
            "residual_median_ms": median(residuals) if residuals else None}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("capture", type=Path)
    p.add_argument("--trace-processor", default="trace_processor_shell")
    args = p.parse_args()
    print(json.dumps(summarize(args.capture, args.trace_processor), indent=2))
