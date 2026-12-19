#!/usr/bin/env python3
"""Decompose Minecraft 1.21.4's game-owned limiter using a fixed-cap rates.json capture."""

import argparse
from bisect import bisect_left
import json
from pathlib import Path
from typing import NamedTuple


class Frame(NamedTuple):
    id: int
    begin_ns: int
    return_marker_ns: int
    queue_ns: int
    wait_calls: int
    late_us: int


def require(condition, message):
    if not condition:
        raise ValueError(message)


def single_event(frame, phase):
    matches = [event for event in frame["events"] if event["phase"] == phase]
    require(len(matches) == 1, f"game frame {frame['id']} needs exactly one {phase} event")
    return matches[0]


def analyze(rates, target):
    require(0 < target < 260, "choose a finite Minecraft FPS limit")
    require(rates["egl_swaps_in_swappy"] == 0, "capture contains Swappy swaps")
    host = rates["host_frame_timeline"]
    attempts = {attempt["id"]: attempt for attempt in host["attempts"]}
    submissions = {frame["submission_sequence"]: frame
                   for frame in rates["frame_timeline"]["frames"]}
    waits = sorted((s["start_monotonic_ns"], s["end_monotonic_ns"])
                   for s in host["scopes"] if s["event"] == "wait")
    wait_starts = [start for start, _ in waits]
    left, right = rates["window_monotonic_ns"]
    complete = []

    for frame in host["game_frames"]:
        boundaries = {e["phase"]: e["monotonic_ns"] for e in frame["events"]
                      if e["phase"] in ("tick_begin", "tick_end")}

        if not (left <= boundaries.get("tick_begin", left - 1)
                <= boundaries.get("tick_end", right + 1) <= right):
            continue

        begin = single_event(frame, "tick_begin")["monotonic_ns"]
        end = single_event(frame, "tick_end")["monotonic_ns"]
        cap = single_event(frame, "fps_limit")
        offer = single_event(frame, "pacing_cap")
        receipt = single_event(frame, "pacing_receipt")
        entry = single_event(frame, "limiter_entry_us")
        ret = single_event(frame, "limiter_return_us")

        require(offer["value"] == cap["value"] == target and receipt["value"] == 0,
                f"game frame {frame['id']} has a different cap or pacing owner")
        require(len(frame["host_attempt_ids"]) == 1, "expected one GLFW swap per game frame")
        attempt = attempts[frame["host_attempt_ids"][0]]
        require(attempt["game_frame_id"] == frame["id"] and attempt["result"] == "ok"
                and len(attempt["native_attempts"]) == 1, "expected one successful GLFW swap")
        native = submissions[attempt["native_attempts"][0]["submission_sequence"]]
        queue = native["queue_buffer_complete_monotonic_ns"]
        require(native["host_attempt_id"] == attempt["id"] and native["swap_succeeded"] is True
                and native["queue_buffer_completions"] == 1 and queue is not None,
                "GLFW swap did not complete exactly one native enqueue")
        require(begin <= offer["monotonic_ns"] <= queue <= receipt["monotonic_ns"]
                <= cap["monotonic_ns"]
                <= entry["monotonic_ns"] <= ret["monotonic_ns"] <= end,
                "unexpected game, swap or limiter event order")

        # Both signed clock deltas are emitted after the last vanilla clock read.
        # Native waits must instead be matched between the actual cap read and these markers.
        first = bisect_left(wait_starts, begin)
        last = bisect_left(wait_starts, end)
        require(all(cap["monotonic_ns"] <= start <= stop <= entry["monotonic_ns"]
                    for start, stop in waits[first:last]),
                "unexpected GLFW wait outside the limiter")
        calls = last - first
        initial, late = entry["value"], ret["value"]
        require(type(initial) is int and type(late) is int and late >= 0,
                "invalid game clock deltas")

        if calls:
            require(initial <= 0, "game waited despite entering past its deadline")
        else:
            # Vanilla stores its first clock reading directly if it never enters its wait loop.
            require(initial == late, "game clock deltas require a wait absent from the trace")

        complete.append(Frame(frame["id"], begin, ret["monotonic_ns"], queue, calls, late))

    require(len(complete) >= 2, "need at least two complete timed game frames")
    require(all(cur.id == prev.id + 1 and cur.begin_ns > prev.return_marker_ns
                and cur.queue_ns > prev.queue_ns
                for prev, cur in zip(complete, complete[1:])),
            "complete game frame sequence has a gap or overlap")

    # Each return is scheduled from the previous actual return. Drop the first frame's
    # delta because its preceding return is outside this matched span.
    intervals = complete[1:]
    n = len(intervals)
    period_ms = 1000 / target
    before_us = sum(frame.late_us for frame in intervals if not frame.wait_calls)
    waited_us = sum(frame.late_us for frame in intervals if frame.wait_calls)
    reconstructed_ms = period_ms + (before_us + waited_us) / n / 1000
    begin_ms = (complete[-1].begin_ns - complete[0].begin_ns) / n / 1e6
    return_ms = (complete[-1].return_marker_ns - complete[0].return_marker_ns) / n / 1e6
    queue_ms = (complete[-1].queue_ns - complete[0].queue_ns) / n / 1e6

    return {
        "cap_fps": target, "complete_game_frames": len(complete), "matched_intervals": n,
        "entered_late_intervals": sum(not f.wait_calls and f.late_us > 0 for f in intervals),
        "no_wait_within_clock_rounding_intervals": sum(
            not f.wait_calls and f.late_us == 0 for f in intervals),
        "waited_intervals": sum(bool(frame.wait_calls) for frame in intervals),
        "glfw_wait_calls": sum(frame.wait_calls for frame in intervals),
        "multi_wait_intervals": sum(frame.wait_calls > 1 for frame in intervals),
        "budget_ms": period_ms,
        "entry_already_late_ms_per_interval": before_us / n / 1000,
        "waited_then_late_ms_per_interval": waited_us / n / 1000,
        "reconstructed_return_interval_ms": reconstructed_ms,
        "observed_return_marker_interval_ms": return_ms,
        "return_marker_minus_reconstructed_us_per_interval": (return_ms - reconstructed_ms) * 1000,
        "reconstructed_game_fps": 1000 / reconstructed_ms,
        "matched_tick_begin_fps": 1000 / begin_ms,
        "matched_native_queue_fps": 1000 / queue_ms,
        "whole_window_queue_fps": rates["submit_fps"],
        "whole_window_display_fps": rates["display_fps"],
        "note": ("Waited-then-late measures the entire vanilla "
                 "wait loop, including dispatch and scheduling. "
                 "The submission phase can vary at the endpoints. "
                 "Display FPS uses the full SurfaceFlinger window.")
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rates", type=Path, help="rates.json or its capture directory")
    parser.add_argument("--target-fps", type=int, default=60)
    args = parser.parse_args()
    path = args.rates / "rates.json" if args.rates.is_dir() else args.rates

    try:
        rates = json.loads(path.read_text())
        if isinstance(rates, list):
            require(len(rates) == 1, "provide a single capture")
            rates = rates[0]
        print(json.dumps(analyze(rates, args.target_fps), indent=2, allow_nan=False))
    except (KeyError, OSError, ValueError) as error:
        parser.exit(2, f"invalid limiter capture: {error}\n")


if __name__ == "__main__":
    main()
