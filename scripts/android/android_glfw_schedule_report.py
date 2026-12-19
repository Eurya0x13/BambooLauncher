#!/usr/bin/env python3
"""Report live GLFW scheduler decisions paired with the native EGL attempt."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re

from android_frame_report import presentation_window, query
from android_frame_schedule_replay import surface_deadline, trace_inputs


DECIDE = re.compile(r"BAMBOO_FDECIDE g=(\d+) b=(\d+) r=(\d+) q=([a-z_]+) f=(\d+) i=(-?\d+) n=(\d+)")
CHOICE = re.compile(r"BAMBOO_FCHOICE v=(\d+) p=(\d+) d=(\d+) t=(\d+)")
VERIFY = re.compile(r"BAMBOO_FVERIFY g=(\d+) b=(\d+) s=(\d+) q=([a-z_]+) v=(\d+)")


def decision_rows(folder, processor, pid, offset):
    return query(processor, folder / "frames.pftrace", f"""
        SELECT s.name, s.ts - {offset} AS stamp,
               (SELECT a.id FROM ancestor_slice(s.id) a WHERE a.name GLOB 'BAMBOO_FHOST_SWAP *'
                ORDER BY a.depth DESC LIMIT 1) AS host_id
        FROM slice s JOIN thread_track tt ON tt.id=s.track_id JOIN thread t USING(utid)
        JOIN process p USING (upid)
        WHERE p.pid = {int(pid)} AND (s.name GLOB 'BAMBOO_FDECIDE *'
                                      OR s.name GLOB 'BAMBOO_FCHOICE *'
                                      OR s.name GLOB 'BAMBOO_FVERIFY *')
        ORDER BY s.ts, s.id
    """)


def summarize(report, rows, physical_period, plans, candidates):
    timeline = report["host_frame_timeline"]
    attempts = {a["id"]: a for a in timeline["attempts"]}
    game_frames = {(f["tid"], f["id"]): f["events"] for f in timeline.get("game_frames", ())}
    candidate_marks = defaultdict(list)

    for c in candidates:
        candidate_marks[c.revision, c.vsync_id, c.expected_ns].append(c)

    native_by_host = defaultdict(list)
    for f in report["frame_timeline"]["frames"]:
        native_by_host[f.get("host_attempt_id")].append(f)

    by_host = defaultdict(lambda: ([], [], []))
    for row in rows:
        host_id = row["host_id"]
        if host_id in ("[NULL]", "", None) or int(host_id) not in attempts:
            continue

        mark = row["name"]
        for kind, pattern in enumerate((DECIDE, CHOICE, VERIFY)):
            if match := pattern.fullmatch(mark):
                by_host[int(host_id)][kind].append((int(row["stamp"]), match))
                break

    counts, verify_counts, pacing = Counter(), Counter(), Counter()
    anomalies = Counter()
    frames = []

    for host_id, native in native_by_host.items():
        if host_id not in attempts:
            anomalies["native_without_host_scope"] += len(native)
            continue

        decision_marks, choices, verifies = by_host[host_id]
        if len(decision_marks) != 1:
            counts["decision_missing" if not decision_marks else "decision_ambiguous"] += 1
            continue

        a = attempts[host_id]
        stamp, decide = decision_marks[0]
        generation, binding, revision = map(int, decide.groups()[:3])
        status = decide[4]
        fps, interval, vblanks = map(int, decide.groups()[4:])

        counts[status] += 1
        row = {"host_attempt_id": host_id, "game_frame_id": a["game_frame_id"], "decision": status,
               "surface_generation": generation, "forecast_binding": binding,
               "display_revision": revision,
               "observed_previous_game_fps": fps or None, "host_accepted_vsync_interval": interval,
               "target_vblanks": vblanks if status == "selected" else None,
               "decision_trace_monotonic_ns": stamp}
        frames.append(row)

        if status != "selected":
            if choices or verifies:
                anomalies["unexpected_choice_or_verify"] += 1
            continue

        pacing[vblanks] += 1

        if interval != 1 or not fps or len(choices) != 1 or len(verifies) > 1:
            anomalies["invalid_plan_ownership"] += 1
            continue

        _, choice = choices[0]
        token, target, cutoff, decision = map(int, choice.groups())
        row.update(candidate_token=token, candidate_present_ns=target, candidate_cutoff_ns=cutoff,
                   decision_monotonic_ns=decision, initial_lead_ns=cutoff-decision)
        candidates_at_choice = [c for c in candidate_marks[revision, token, target]
                                if c.observed_ns <= decision]

        if not candidates_at_choice:
            anomalies["candidate_not_visible_at_decision"] += 1

        previous = (game_frames.get((a["tid"], a["game_frame_id"] - 1), ()) if a["game_frame_id"]
                    else ())
        fps_events = [e for e in previous if e["phase"] == "fps_limit"]

        if fps_events:
            if (len(fps_events) != 1 or fps_events[0]["monotonic_ns"] > decision
                    or fps_events[0]["value"] != fps):
                anomalies["unexpected_previous_game_cap"] += 1

        if not verifies:
            verify_counts["verification_missing"] += 1
            continue

        checked, verify = verifies[0]
        key = tuple(map(int, verify.groups()[:3]))
        matches = [f for f in native if (
            f["surface_generation"], f["surface_binding"], f["submission_sequence"]) == key]

        if len(matches) != 1:
            anomalies["verify_without_unique_egl_attempt"] += 1
            continue

        matched, = matches
        outcome = verify[4]
        verify_counts[outcome] += 1

        if (int(verify[5]) != token
                or not (decision <= stamp <= checked <= matched["swap_begin_monotonic_ns"])
                or (outcome == "verified" and key[:2] != (generation, binding))):
            anomalies["verify_order_or_identity"] += 1

        row.update(native_verification=outcome, verification_trace_monotonic_ns=checked,
                   native_swap_key=key, egl_frame_id=matched["egl_frame_id"],
                   swap_succeeded=matched["swap_succeeded"])

        if outcome == "verified":
            current_plans = plans.get(key, ())
            native_cutoffs = []

            if len(current_plans) == 1:
                for candidate in candidates_at_choice:
                    limit = surface_deadline(
                        candidate, current_plans[0], min(1_000_000, physical_period//8))
                    if limit is not None:
                        native_cutoffs.append(min(limit, candidate.deadline_ns, cutoff))

            if len(set(native_cutoffs)) == 1:
                row["reconciled_cutoff_ns"] = native_cutoffs[0]

            rendered = matched["timestamps"]["rendering_complete"]["monotonic_ns"]
            queued = matched["queue_buffer_complete_monotonic_ns"]
            presented = matched["timestamps"]["display_present"]["monotonic_ns"]
            row["matched_present_near_candidate"] = (
                abs(presented-target) < physical_period//2
                if matched["surfaceflinger_exact_present_match"] and presented is not None
                        else None)
            row["recorded_queue_and_render_by_cutoff"] = (
                max(queued, rendered) <= row["reconciled_cutoff_ns"]
                if "reconciled_cutoff_ns" in row and queued is not None and rendered is not None
                        else None)

    return {"native_attempts": sum(map(len, native_by_host.values())), "decision_counts": counts,
            "verify_counts": verify_counts, "selected_vblanks": pacing, "anomalies": anomalies,
            "software_frame_limit_owner": "game", "frames": frames}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    parser.add_argument("--trace-processor", default="trace_processor_shell")
    args = parser.parse_args()
    report, = json.loads((args.run / "rates.json").read_text())
    _, period, _ = presentation_window(args.run)
    offset = report["window_boot_ns"][0] - report["window_monotonic_ns"][0]
    rows = decision_rows(args.run, args.trace_processor, report["pid"], offset)
    plans, candidates = trace_inputs(args.run, args.trace_processor, report)

    print(json.dumps(summarize(report, rows, period, plans, candidates), indent=2))


if __name__ == "__main__":
    main()
