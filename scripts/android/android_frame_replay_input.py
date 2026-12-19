#!/usr/bin/env python3
"""Extract contiguous Minecraft pre-swap wall times from a 60 FPS rates.json."""

import argparse
from bisect import bisect_right
import hashlib
import json
from pathlib import Path
import statistics
from typing import NamedTuple

from android_glfw_limiter_report import require, single_event


CAP = 60
BEFORE_SWAP = ("tick_begin", "render_begin", "render_end", "draw_ready", "pacing_cap")
AFTER_SWAP = ("pacing_receipt", "fps_limit", "limiter_entry_us", "limiter_return_us", "tick_end")


class Frame(NamedTuple):
    id: int
    submission: int
    tick_begin_ns: int
    tick_end_ns: int
    swap_begin_ns: int
    limiter_return_ns: int


def complete_frames(report):
    require(report["egl_swaps_in_swappy"] == 0, "expected game-owned system EGL")
    timeline = report["host_frame_timeline"]
    native_frames = report["frame_timeline"]["frames"]
    attempts = {a["id"]: a for a in timeline["attempts"]}
    swaps = {f["host_attempt_id"]: f for f in native_frames}

    require(len(attempts) == len(timeline["attempts"]) and len(swaps) == len(native_frames),
            "ambiguous trace swap IDs")
    require(len({(s["surface_generation"], s["surface_binding"]) for s in swaps.values()}) == 1,
            "expected a stable surface binding")
    left, right = report["window_monotonic_ns"]
    frames = []

    for game in timeline["game_frames"]:
        boundaries = {e["phase"]: e["monotonic_ns"] for e in game["events"]
                      if e["phase"] in ("tick_begin", "tick_end")}

        if (not left <= boundaries.get("tick_begin", left - 1)
                <= boundaries.get("tick_end", right + 1) <= right):
            continue

        game_id = game["id"]
        require(len(game["host_attempt_ids"]) == 1, f"frame {game_id} needs one GLFW swap")
        host_id, = game["host_attempt_ids"]
        host, swap = attempts[host_id], swaps[host_id]
        require(host["game_frame_id"] == game_id and host["tid"] == game["tid"] == report["tid"]
                and host["swap_interval_request"] == 0 and host["result"] == "ok"
                and host["surface_generation_at_entry"] == host["surface_generation_at_return"]
                == swap["surface_generation"],
                f"frame {game_id} has an inconsistent GLFW swap")
        native_link = {field: swap[field] for field in
                       ("surface_generation", "surface_binding", "submission_sequence",
                        "egl_frame_id")}
        require(host["native_attempts"] == [native_link] and swap["swap_succeeded"] is True
                and swap["queue_buffer_completions"] == 1
                and swap["queue_buffer_complete_monotonic_ns"] is not None,
                f"frame {game_id} needs one successful EGL swap and enqueue")

        events = {phase: single_event(game, phase) for phase in BEFORE_SWAP + AFTER_SWAP}
        require(events["pacing_cap"]["value"] == events["fps_limit"]["value"] == CAP
                and events["pacing_receipt"]["value"] == 0,
                f"frame {game_id} needs the game-owned {CAP} FPS limiter")
        host_begin = host["start_monotonic_ns"]
        times = [
            *(events[phase]["monotonic_ns"] for phase in BEFORE_SWAP),
            host_begin, swap["swap_begin_monotonic_ns"], swap["queue_buffer_complete_monotonic_ns"],
            swap["swap_return_monotonic_ns"], host["end_monotonic_ns"],
            *(events[phase]["monotonic_ns"] for phase in AFTER_SWAP),
        ]
        require(times == sorted(times), f"frame {game_id} has out-of-order phase markers")
        frames.append(Frame(game_id, swap["submission_sequence"], times[0], times[-1],
                            host_begin, events["limiter_return_us"]["monotonic_ns"]))

    require(len(frames) > 1, "need two complete consecutive frames")

    return frames


def extract(report, count):
    frames = complete_frames(report)
    if count is not None:
        require(0 < count < len(frames), f"choose between 1 and {len(frames) - 1} replay frames")
        frames = frames[:count + 1]

    waits = sorted((s["start_monotonic_ns"], s["end_monotonic_ns"])
                   for s in report["host_frame_timeline"]["scopes"] if s["event"] == "wait")
    wait_ends = [end for _, end in waits]
    require(all(start <= end for start, end in waits)
            and all(a[1] <= b[0] for a, b in zip(waits, waits[1:])), "overlapping GLFW wait scopes")
    work = []
    for previous, current in zip(frames, frames[1:]):
        start, end = previous.limiter_return_ns, current.swap_begin_ns
        require(previous.id + 1 == current.id and previous.submission + 1 == current.submission
                and start <= previous.tick_end_ns <= current.tick_begin_ns < end,
                f"gap or overlap between game frames {previous.id} and {current.id}")
        next_wait = bisect_right(wait_ends, start)
        require(next_wait == len(waits) or waits[next_wait][0] >= end,
                f"GLFW wait overlaps replay interval for frame {current.id}")
        work.append((end - start + 500) // 1_000)

    return frames, work


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rates", type=Path, help="rates.json or the directory containing it")
    parser.add_argument("output", type=Path,
                        help="microseconds text file, with metadata in a sibling .json")
    parser.add_argument("--frames", type=int,
                        help="take the first N frames (default: entire contiguous span)")
    args = parser.parse_args()
    source = args.rates / "rates.json" if args.rates.is_dir() else args.rates
    output = args.output
    metadata_path = output.with_suffix(".json")

    try:
        require(len({p.resolve() for p in (source, output, metadata_path)}) == 3,
                "input, output and metadata paths must be distinct")
        raw = source.read_bytes()
        report = json.loads(raw)

        if isinstance(report, list):
            require(len(report) == 1, "provide a single rates capture")
            report = report[0]

        frames, work = extract(report, args.frames)
        data = "".join(f"{duration}\n" for duration in work).encode("ascii")
        ordered = sorted(work)
        metadata = {
            "source_rates": str(source),
            "source_rates_sha256": hashlib.sha256(raw).hexdigest(),
            "source_round": report["round"],
            "source_cap_fps": CAP,
            "render_tid": report["tid"],
            "source_window_monotonic_ns": report["window_monotonic_ns"],
            "anchor_frame_id": frames[0].id,
            "first_frame_id": frames[1].id,
            "last_frame_id": frames[-1].id,
            "first_submission_sequence": frames[1].submission,
            "last_submission_sequence": frames[-1].submission,
            "anchor_limiter_return_monotonic_ns": frames[0].limiter_return_ns,
            "last_glfw_swap_begin_monotonic_ns": frames[-1].swap_begin_ns,
            "definition": ("Previous frame's limiter_return_us trace timestamp to current frame's "
                           "GLFW swap entry (BAMBOO_FHOST_SWAP), rounded to nearest microsecond. "
                           "The limiter marker is emitted at the final vanilla clock update."),
            "scope": (
                "Elapsed time includes frame bookkeeping, ticks, draw work, pre-swap dispatch, "
                "and any delays within those boundaries. The limiter wait and EGL swap calls lie "
                "outside the interval. Display presentation timing is unused."),
            "verified_overlapping_glfw_waits": 0,
            "work_file_sha256": hashlib.sha256(data).hexdigest(),
            "frame_count": len(work),
            "over_60_fps_budget_frames": sum(us * CAP > 1_000_000 for us in work),
            "work_us": {
                "min": ordered[0], "mean": statistics.mean(work), "median": statistics.median(work),
                "p95_nearest_rank": ordered[(95 * len(work) + 99) // 100 - 1],
                "p99_nearest_rank": ordered[(99 * len(work) + 99) // 100 - 1], "max": ordered[-1],
            },
        }

        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes(data)
        metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")
    except (KeyError, TypeError, OSError, ValueError) as error:
        parser.exit(2, f"invalid frame replay input: {error}\n")


if __name__ == "__main__":
    main()
