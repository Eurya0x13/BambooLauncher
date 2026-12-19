#!/usr/bin/env python3
"""Replay a fixed presentation cadence on a recorded Android game timeline."""

import argparse
from bisect import bisect_left, bisect_right
from collections import Counter, defaultdict
from dataclasses import dataclass
import json
from pathlib import Path
import re

from android_frame_report import presentation_window, query


PLAN = re.compile(r"BAMBOO_FPLAN g=(\d+) b=(\d+) s=(\d+) r=(\d+) d=(\d+) i=(\d+) l=(\d+)")
VSYNC = re.compile(r"BAMBOO_FVSYNC r=(\d+) v=(\d+) d=(\d+) p=(\d+)")


@dataclass(frozen=True)
class Plan:
    observed_ns: int
    revision: int
    deadline_ns: int
    period_ns: int
    latency_ns: int


@dataclass(frozen=True)
class Candidate:
    observed_ns: int
    revision: int
    vsync_id: int
    deadline_ns: int
    expected_ns: int


@dataclass(frozen=True)
class HostInputs:
    observed_ns: int
    game_fps_limit: int
    fps_observed_ns: int
    plan: Plan


def glfw_inputs(report, plans, physical_period):
    timeline = report.get("host_frame_timeline") or {}
    attempts = {a["id"]: a for a in timeline.get("attempts", ())}
    game_frames = {(f["tid"], f["id"]): f["events"] for f in timeline.get("game_frames", ())}
    by_binding = defaultdict(list)

    for key, snapshots in plans.items():
        if len(snapshots) == 1:
            by_binding[key[:2]].append(snapshots[0])

    for snapshots in by_binding.values():
        snapshots.sort(key=lambda p: p.observed_ns)

    times = {binding: [p.observed_ns for p in snapshots]
             for binding, snapshots in by_binding.items()}

    inputs = {}

    for frame in report["frame_timeline"]["frames"]:
        binding = frame["surface_generation"], frame["surface_binding"]
        key = (*binding, frame["submission_sequence"])
        a = attempts.get(frame.get("host_attempt_id"))

        if (not a or a.get("surface_generation_at_entry") != binding[0]
                or a.get("game_frame_id") is None or len(a["native_attempts"]) != 1):
            continue

        now = a["start_monotonic_ns"]
        if now > frame["swap_begin_monotonic_ns"]:
            continue

        tid, game_id = a["tid"], a["game_frame_id"]
        current = game_frames.get((tid, game_id), ())
        ready = [e for e in current if e["phase"] == "draw_ready" and e["monotonic_ns"] <= now]
        previous = game_frames.get((tid, game_id - 1), ())
        fps = [e for e in previous if e["phase"] == "fps_limit"
               and isinstance(e.get("value"), int) and 0 < e["value"] <= 260]
        previous_end = [e for e in previous if e["phase"] == "tick_end"]

        # The current iteration reads the limit after swap. Only the completed
        # previous iteration's value can inform this shadow decision.
        if (len(ready) != 1 or len(fps) != 1 or len(previous_end) != 1
                or not fps[0]["monotonic_ns"] <= previous_end[0]["monotonic_ns"] <= now):
            continue

        index = bisect_right(times.get(binding, ()), now) - 1
        if index < 0:
            continue

        plan = by_binding[binding][index]
        if now - plan.observed_ns <= 2 * physical_period:
            inputs[key] = HostInputs(now, fps[0]["value"], fps[0]["monotonic_ns"], plan)

    return inputs


def trace_inputs(folder, processor, report):
    offset = report["window_boot_ns"][0] - report["window_monotonic_ns"][0]
    rows = query(processor, folder / "frames.pftrace", f"""
        SELECT s.name, s.ts - {offset} AS mono FROM slice s
        JOIN thread_track tt ON tt.id = s.track_id JOIN thread t USING (utid)
        JOIN process p USING (upid)
        WHERE p.pid = {int(report["pid"])} AND s.dur >= 0 AND (
            s.name GLOB 'BAMBOO_FPLAN *' OR s.name GLOB 'BAMBOO_FVSYNC *'
        ) ORDER BY s.ts
    """)
    plans = defaultdict(list)
    candidates = []

    for row in rows:
        stamp = int(row["mono"])
        if match := PLAN.fullmatch(row["name"]):
            generation, binding, sequence, revision, deadline, period, latency = (
                map(int, match.groups()))
            plans[generation, binding, sequence].append(
                Plan(stamp, revision, deadline, period, latency))
        elif match := VSYNC.fullmatch(row["name"]):
            candidates.append(Candidate(stamp, *map(int, match.groups())))

    return plans, candidates


def surface_deadline(candidate, plan, tolerance):
    # EGL reports the next compositor deadline. Compare the two predictions
    # for the same slot on this Surface, rather than treating the token as bound.
    first_present = plan.deadline_ns + plan.latency_ns
    cycles = (candidate.expected_ns - first_present + plan.period_ns // 2) // plan.period_ns
    deadline = plan.deadline_ns + cycles * plan.period_ns

    if (cycles >= 0 and abs(candidate.expected_ns - deadline - plan.latency_ns) <= tolerance
            and abs(candidate.deadline_ns - deadline) <= tolerance):
        return deadline

    return None


def replay(frames, intervals, plans, candidates, physical_period, target_vblanks, minimum_lead_ns,
           host_inputs=None):
    if min(physical_period, target_vblanks) <= 0 or minimum_lead_ns < 0:
        raise ValueError("positive display period and cadence, and nonnegative lead time required")

    candidates = sorted(candidates, key=lambda c: c.observed_ns)
    observations = [candidate.observed_ns for candidate in candidates]
    tolerance = min(1_000_000, physical_period // 8)
    binding = last_target = None
    decisions = []

    for frame in frames:
        key = frame["surface_generation"], frame["surface_binding"], frame["submission_sequence"]
        plan_list = plans.get(key, ())
        host_id = frame.get("host_attempt_id")
        interval = intervals.get(host_id)
        record = dict(zip(("surface_generation", "surface_binding", "submission_sequence"), key))
        record["egl_frame_id"] = frame["egl_frame_id"]
        record["host_attempt_id"] = host_id

        if interval != 1:
            last_target = None

        decisions.append(record)
        vblanks = target_vblanks
        if host_inputs is None:
            if len(plan_list) != 1:
                record["decision"] = ("missing_egl_timing" if not plan_list
                                      else "ambiguous_egl_timing")
                continue

            plan, = plan_list
            now = plan.observed_ns
        elif context := host_inputs.get(key):
            plan = context.plan
            now = context.observed_ns

            if plan.observed_ns > now or context.fps_observed_ns > now:
                record["decision"] = "glfw_context_from_future"
                continue

            if context.game_fps_limit < 260:
                panel_millihz = (1_000_000_000_000 + physical_period // 2) // physical_period
                cap_millihz = context.game_fps_limit * 1000
                vblanks = max(vblanks, (panel_millihz + cap_millihz - 1) // cap_millihz)

            record.update(prior_game_fps=context.game_fps_limit,
                          prior_game_fps_observed_ns=context.fps_observed_ns,
                          egl_plan_observed_ns=plan.observed_ns, target_vblanks=vblanks)
        else:
            record["decision"] = "missing_glfw_context"
            continue

        record["decision_monotonic_ns"] = now
        if now > frame["swap_begin_monotonic_ns"]:
            record["decision"] = "egl_timing_after_swap_entry"
            continue

        if binding != (*key[:2], plan.revision, vblanks):
            binding = (*key[:2], plan.revision, vblanks)
            last_target = None

        if interval != 1:
            record["decision"] = "vsync_interval_unavailable_or_not_one"
            continue

        if abs(plan.period_ns - physical_period) > tolerance:
            record["decision"] = "display_period_mismatch"
            continue

        cadence = vblanks * plan.period_ns

        low = bisect_left(observations, now - 2 * physical_period)
        high = bisect_right(observations, now)
        latest = {c.vsync_id: c for c in candidates[low:high] if c.revision == plan.revision}
        available = []
        rejected = Counter()

        for slot in latest.values():
            egl_deadline = surface_deadline(slot, plan, tolerance)
            cutoff = min(egl_deadline, slot.deadline_ns) if egl_deadline is not None else None
            expected = slot.expected_ns

            if cutoff is None:
                rejected["egl_and_choreographer_disagree"] += 1
            elif cutoff < now + minimum_lead_ns:
                rejected["insufficient_lead"] += 1
            elif last_target is not None and expected <= last_target + tolerance:
                rejected["slot_already_passed_or_reserved"] += 1
            # For divided cadence, use the previous slot so small clock drift
            # cannot accumulate from the first frame of a long capture.
            elif (vblanks > 1 and last_target is not None
                  and (expected - last_target + tolerance) % cadence > 2 * tolerance):
                rejected["outside_cadence_phase"] += 1
            else:
                available.append((slot, cutoff))

        if not available:
            record["decision"] = "no_eligible_slot"
            record["rejected_slots"] = dict(rejected) if latest else {"no_recent_candidates": 1}
            continue

        slot, cutoff = min(available, key=lambda item: (
            item[0].expected_ns, -item[0].observed_ns, item[0].vsync_id))
        last_target = slot.expected_ns
        record.update(
            decision="candidate_selected", candidate_vsync_id=slot.vsync_id,
            candidate_observed_monotonic_ns=slot.observed_ns,
            candidate_deadline_monotonic_ns=slot.deadline_ns,
            candidate_expected_present_monotonic_ns=slot.expected_ns,
            decision_cutoff_monotonic_ns=cutoff, lead_ns=cutoff - now,
        )

        if host_inputs is not None:
            # Audit the choice using the later EGL observation. This result
            # never changes a decision made at the earlier GLFW boundary.
            checked = "unavailable"
            if (len(plan_list) == 1
                    and now <= plan_list[0].observed_ns <= frame["swap_begin_monotonic_ns"]):
                latest_plan, = plan_list
                native_cutoff = (surface_deadline(slot, latest_plan, tolerance)
                                 if latest_plan.revision == plan.revision
                                 and abs(latest_plan.period_ns - physical_period) <= tolerance
                                 else None)

                if native_cutoff is None:
                    checked = "prediction_changed"
                elif min(native_cutoff, slot.deadline_ns,
                         cutoff) < latest_plan.observed_ns + minimum_lead_ns:
                    checked = "insufficient_lead"
                else:
                    checked = "consistent"

            record["native_revalidation"] = checked

        # Observations below are for audit. The next choice only depends on
        # the slot already reserved, never on this actual frame's outcome.
        queued = frame["queue_buffer_complete_monotonic_ns"]
        rendered = frame["timestamps"]["rendering_complete"]["monotonic_ns"]
        present = frame["timestamps"]["display_present"]["monotonic_ns"]
        record["recorded_queue_and_render_complete_by_deadline"] = (
            max(queued, rendered) <= cutoff if queued is not None and rendered is not None
            else None)
        record["recorded_present_in_candidate_time_window"] = (
            abs(present - slot.expected_ns) < physical_period // 2
            if frame["surfaceflinger_exact_present_match"] and present is not None else None)

    return {
        "decision_stage": "glfw" if host_inputs is not None else "native_egl",
        "software_frame_limit_owner": "game",
        "recorded_display_period_ns": physical_period,
        "target_vblanks": target_vblanks,
        "minimum_lead_ns": minimum_lead_ns,
        "candidate_time_match_tolerance_ns": tolerance,
        "decision_counts": dict(Counter(row["decision"] for row in decisions)),
        "native_revalidation_counts": dict(Counter(row["native_revalidation"] for row in decisions
                                                  if "native_revalidation" in row)),
        "decisions": decisions,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path,
                        help="capture directory with frames.pftrace and rates.json")
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    parser.add_argument("--target-vblanks", type=int, required=True)
    parser.add_argument("--decision-stage", choices=("native-egl", "glfw"), default="native-egl")
    parser.add_argument("--minimum-lead-us", type=int, default=0,
                        help="explicit replay budget, no calibrated default")
    args = parser.parse_args()
    try:
        report, = json.loads((args.run / "rates.json").read_text())
        _, period, _ = presentation_window(args.run)
        plans, candidates = trace_inputs(args.run, args.trace_processor, report)
        attempts = (report.get("host_frame_timeline") or {}).get("attempts", ())
        intervals = {attempt["id"]: attempt["swap_interval_request"] for attempt in attempts}
        frames = report["frame_timeline"]["frames"]
        result = replay(frames, intervals, plans, candidates, period,
                        args.target_vblanks, args.minimum_lead_us * 1000,
                        glfw_inputs(report, plans, period) if args.decision_stage == "glfw"
                                else None)

        print(json.dumps(result, indent=2))
    except (OSError, ValueError, KeyError) as error:
        parser.exit(2, f"{error}\n")


if __name__ == "__main__":
    main()
