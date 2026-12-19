#!/usr/bin/env python3
"""Check the opt-in vanilla 1.21.4 live-cap scenario on a 120 Hz game window."""

import argparse
from bisect import bisect_right
from collections import Counter
import csv
import json
import math
from pathlib import Path
from statistics import median

from android_frame_report import SWAPS, query


def check(rows, require_focus_loss=False):
    phases = [(60, "30", 30), (120, "60", 60), (240, "90", 90), (299, "120", 120),
              (300, "post_swap_30", 120), (350, "30_after_swap", 30),
              (410, "unlimited", 260), (830, "focus_30", 30)]

    if len(rows) != phases[-1][0]:
        raise ValueError(f"expected 830 in-world frames, found {len(rows)}")

    summary = {}
    previous_clock = None
    lost_focus = regained_focus = False

    for number, row in enumerate(rows):
        _, phase, offered = next(stage for stage in phases if number < stage[0])
        effective = 30 if phase == "post_swap_30" else offered
        accepted = offered not in (90, 260)
        paced, waits, focused = (int(row[k]) for k in ("paced", "waits", "focused"))

        if (int(row["frame"]), row["phase"], int(row["offered"]), int(row["effective"])) != (
                number, phase, offered, effective):
            raise ValueError(f"frame {number}: wrong frame, phase or game cap: {row}")

        if paced != int(accepted) or waits < 0 or ((paced or effective == 260) and waits):
            raise ValueError(f"frame {number}: invalid pacing owner or duplicate wait: {row}")

        deadline, clock = (float(row[k]) for k in ("vanilla_deadline", "vanilla_clock"))
        if effective < 260:
            if not (math.isfinite(clock) and math.isfinite(deadline)):
                raise ValueError(f"frame {number}: game deadline or clock update missing")

            if previous_clock is not None and (clock < previous_clock or
                    not math.isclose(deadline, previous_clock + 1 / effective, rel_tol=0,
                                     abs_tol=1e-7)):
                raise ValueError(f"frame {number}: game limiter resumed from the wrong clock")

            if not paced and clock < deadline:
                raise ValueError(f"frame {number}: client limiter returned before its deadline")

            previous_clock = clock
        elif not (math.isnan(clock) and math.isnan(deadline)):
            raise ValueError(f"frame {number}: unexpected limiter on an unlimited frame")

        if focused not in (0, 1):
            raise ValueError(f"frame {number}: invalid focus flag")

        if phase == "focus_30":
            if not focused:
                lost_focus = True
            elif lost_focus:
                regained_focus = True

        stats = summary.setdefault(
            phase, {"frames": 0, "paced": 0, "game_wait_calls": 0, "frames_with_game_wait": 0,
                    "unfocused": 0})
        stats["frames"] += 1
        stats["paced"] += paced
        stats["game_wait_calls"] += waits
        stats["frames_with_game_wait"] += int(waits != 0)
        stats["unfocused"] += 1 - focused

    if not summary["90"]["game_wait_calls"]:
        raise ValueError("no timed game wait was exercised after handoff was refused")

    if require_focus_loss and not regained_focus:
        raise ValueError("no in-world focus loss followed by regain in the 30 FPS phase")

    return summary


def check_trace(rows, trace, processor):
    spans = [(int(row["begin_monotonic_ns"]), int(row["end_monotonic_ns"])) for row in rows]
    if any(end <= start or (i and start < spans[i - 1][1]) for i, (start, end) in enumerate(spans)):
        raise ValueError("game frame windows are empty, overlap or run backwards")

    diagnostics = query(processor, trace, """SELECT name, severity, value FROM stats
        WHERE severity IN ('error','data_loss') AND value>0""")

    if any(item["severity"] == "data_loss" for item in diagnostics):
        raise ValueError("Perfetto reported data loss")

    clocks = query(processor, trace, """SELECT ts-clock_value AS offset, start_ts, end_ts
        FROM clock_snapshot, trace_bounds WHERE clock_name='MONOTONIC'""")
    offsets = [int(clock["offset"]) for clock in clocks]

    if not offsets or max(offsets) - min(offsets) > 20000:
        raise ValueError("unstable MONOTONIC to trace clock alignment")

    offset = int(median(offsets))
    start, end = spans[0][0] + offset, spans[-1][1] + offset

    if start < int(clocks[0]["start_ts"]) or end > int(clocks[0]["end_ts"]):
        raise ValueError("Perfetto does not cover the game-frame windows")

    threads = query(processor, trace, f"""SELECT DISTINCT tt.utid FROM slice s
        JOIN thread_track tt ON tt.id=s.track_id WHERE s.ts BETWEEN {start} AND {end}
        AND s.name GLOB 'BAMBOO_FHOST_SWAP *'""")

    if len(threads) != 1:
        raise ValueError(
            "expected one traced Bamboo render thread; include package:game in atrace_apps")

    utid = int(threads[0]["utid"])
    events = query(processor, trace, f"""SELECT s.ts, s.dur, s.name,
        EXISTS(SELECT 1 FROM ancestor_slice(s.id) a WHERE a.name='Bamboo Swappy swap') AS via_swappy
        FROM slice s JOIN thread_track tt ON tt.id=s.track_id WHERE tt.utid={utid}
        AND s.ts BETWEEN {start} AND {end} AND (
          (s.name IN ({SWAPS}) AND NOT EXISTS(SELECT 1 FROM ancestor_slice(s.id) a
                                              WHERE a.name IN ({SWAPS})))
          OR (s.name='queueBuffer'
              AND NOT EXISTS(SELECT 1 FROM ancestor_slice(s.id) a WHERE a.name='queueBuffer'))
          OR s.name='BAMBOO_FHOST_WAIT')""")
    begins = [span[0] for span in spans]
    counts = [Counter() for _ in spans]

    for event in events:
        stamp, duration = int(event["ts"]) - offset, int(event["dur"])
        frame = bisect_right(begins, stamp) - 1

        if frame < 0 or duration < 0 or stamp + duration > spans[frame][1]:
            raise ValueError(f"render-thread event outside a measured game frame: {event}")

        counter = counts[frame]
        if event["name"] == "BAMBOO_FHOST_WAIT":
            counter["waits"] += 1
        elif event["name"] == "queueBuffer":
            counter["queues"] += 1
        else:
            counter["swaps"] += 1
            counter["swappy"] += int(event["via_swappy"])

    totals = Counter()
    for i, (row, count) in enumerate(zip(rows, counts)):
        if (count["swaps"], count["queues"], count["swappy"], count["waits"]) != (
                1, 1, int(row["paced"]), int(row["waits"])):
            raise ValueError(f"frame {i}: native swap, queue or wait "
                             f"disagrees with game evidence: {dict(count)}")
        totals.update(count)

    return {**totals, "trace_diagnostics": diagnostics}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--require-focus-cycle", action="store_true")
    parser.add_argument("--trace", type=Path,
                        help="independently cross-check each game frame in Perfetto")
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    args = parser.parse_args()
    try:
        with args.report.open(newline="") as source:
            rows = list(csv.DictReader(source, delimiter="\t"))

        result = {"phases": check(rows, args.require_focus_cycle)}
        if args.trace:
            result["native"] = check_trace(rows, args.trace, args.trace_processor)

        print(json.dumps(result, indent=2))
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.exit(1, f"{error}\n")
