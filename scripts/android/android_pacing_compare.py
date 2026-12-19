#!/usr/bin/env python3
"""Compare two loaded Minecraft frame captures. Exit 2 for invalid measurements."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import statistics
import sys

from android_frame_report import cadence, measure, presentation_window, render_rates


TEMPERATURES = ("cpu_c", "gpu_cached_c", "battery_c")
SCENE = ("workload", "world_archive_sha256", "player_position", "resolution", "renderer",
         "terrain", "vsync", "panel_hz", "warmup", "seconds", "target_fps")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_json(path):
    return json.loads(path.read_text())


def audit_submissions(rates, backend, game_cap, protocol="legacy"):
    frames = rates["frame_timeline"]["frames"]
    host = rates["host_frame_timeline"]
    attempts = {a["id"]: a for a in host["attempts"]}
    ticks = {t["id"]: t for t in host["game_frames"]}
    waits = sum(s["event"] == "wait" for s in host["scopes"])
    swappy = backend == "swappy"

    require(frames and len(frames) == rates["egl_swap_calls"],
            "native frame and swap counts disagree")
    require(rates["egl_swaps_in_swappy"] == (len(frames) if swappy else 0),
            "mixed or incorrect swap route")
    require(not swappy or waits == 0, "Swappy owns pacing but the game performed a timed GLFW wait")
    require(len({(f["surface_generation"], f["surface_binding"]) for f in frames}) == 1,
            "surface changed during the observation window")
    sequences = sorted(f["submission_sequence"] for f in frames)
    require(sequences == list(range(sequences[0], sequences[0]+len(frames))),
            "native submission IDs have gaps or duplicates")
    edge_returns = 0
    for frame in frames:
        require(frame["swap_succeeded"] is True and frame["queue_buffer_completions"] == 1
                and frame["queue_buffer_complete_monotonic_ns"] is not None,
                f"submission {frame['submission_sequence']} lacks "
                f"one successful swap and one queue completion")
        attempt = attempts.get(frame["host_attempt_id"])
        require(attempt and len(attempt["native_attempts"]) == 1
                and attempt["native_attempts"][0]["submission_sequence"]
                == frame["submission_sequence"],
                "native submission cannot be linked to one successful GLFW swap")

        if attempt["result"] != "ok":
            # Native and GLFW returns can follow the final physical presentation.
            require(attempt["result"] is None
                    and frame["swap_return_monotonic_ns"] > rates["window_monotonic_ns"][1]
                    and attempt["end_monotonic_ns"] >= frame["swap_return_monotonic_ns"],
                    "missing or failed GLFW return inside the observation window")
            edge_returns += 1

        tick = ticks.get(attempt["game_frame_id"])
        require(tick and tick["host_attempt_ids"] == [attempt["id"]],
                "missing or ambiguous game-frame link")
        caps = [event for event in tick["events"] if event["phase"] == "fps_limit"]
        require(len(caps) == 1 and caps[0]["value"] == game_cap
                and caps[0]["monotonic_ns"] >= attempt["end_monotonic_ns"],
                "missing or incorrect post-swap game limiter observation")
        before = [e for e in tick["events"] if e["phase"] == "pacing_cap"]
        receipts = [e for e in tick["events"] if e["phase"] == "pacing_receipt"]

        if protocol == "same_frame":
            require(len(before) == len(receipts) == 1 and before[0]["value"] == game_cap
                    and before[0]["monotonic_ns"] <= attempt["start_monotonic_ns"],
                    "missing or incorrect pre-swap cap or handoff receipt")
            require(receipts[0]["value"] == int(swappy)
                    and attempt["end_monotonic_ns"] <= receipts[0]["monotonic_ns"]
                    <= caps[0]["monotonic_ns"],
                    "handoff receipt disagrees with native swap route or game limiter order")
        else:
            require(not before and not receipts, "same-frame evidence in a legacy capture")

    return {"submissions": len(frames), "swappy_submissions": rates["egl_swaps_in_swappy"],
            "host_return_marker_beyond_right_edge": edge_returns,
            "game_cap_per_submission": game_cap, "game_timed_waits": waits}


def thermal_window(folder, window):
    gate = read_json(folder / "steady-state.json")
    limits = gate["limits"]
    require(all(name in limits for name in TEMPERATURES)
            and all(0 <= gate["absolute_half_mean_differences"][k]
                    <= limit for k, limit in limits.items()),
            "loaded thermal stability check failed")
    samples = [json.loads(s) for s in (folder / "run-conditions.jsonl").read_text().splitlines()]
    times = [s["boot_s"] for s in samples]
    require(all(a < b for a, b in zip(times, times[1:])), "thermal sample times are discontinuous")
    start, end = (v / 1e9 for v in window)
    require(gate["first_boot_s"] < gate["last_boot_s"] <= start and times[0] <= start
            and end <= times[-1],
            "thermal telemetry does not bracket the measurement after a loaded stability check")
    preloaded = [s for s in samples if gate["first_boot_s"] <= s["boot_s"] <= gate["last_boot_s"]]
    require(preloaded and all(s["thermal_status"] == 0 for s in preloaded),
            "thermal throttling during loaded stability check")
    period_s = gate["window_s"] - (gate["last_boot_s"]-gate["first_boot_s"])
    require(period_s > 0
            and all(b-a <= 2*period_s for a,b in zip(times,times[1:]) if a < end and start < b),
            "thermal sampling gap spans more than two scheduled polls")
    inside = [s for s in samples if start <= s["boot_s"] <= end]
    require(len(inside) >= 4 and all(s["thermal_status"] == 0 for s in inside),
            "need three fully sampled in-window intervals and "
            "thermal status zero throughout the observed samples")
    means = {k: statistics.mean(s[k] for s in inside[1:]) for k in TEMPERATURES}
    require(all(math.isfinite(v) for v in means.values()), "invalid thermal reading")

    return {"limits": limits, "loaded_intervals": len(inside)-1, "mean_c": means}


def summarize(folder, processor):
    audit, scene = (read_json(folder / f) for f in ("capture.json", "scenario.json"))
    backend = audit["observed_backend_by_swap_trace"]
    require(backend in ("swappy", "system-egl") and backend == audit["expected_backend"],
            "unexpected presentation backend")
    require(audit["trace_data_loss"] == [] and audit["fallback_messages"] == [],
            "trace loss or presentation fallback")

    if processor:
        rates = measure(folder, processor, prefer_swappy=backend == "swappy")
    else:
        rates, = read_json(folder / "rates.json")

    stamps, period, _ = presentation_window(folder)
    require(rates["window_monotonic_ns"] == [stamps[0], stamps[-1]],
            "Perfetto and game-layer windows disagree")
    require(rates["pid"] == int((folder / "pid.txt").read_text()) and
            audit["surfaceflinger_layer"] == (folder / "layer.txt").read_text().strip()
            == rates["buffer_queue"]["surfaceflinger_layer"],
            "process or game layer does not match")
    require(abs(audit["surfaceflinger_refresh_hz"] - 1e9/period) < .1,
            "display refresh metadata disagrees")
    require(audit["requested_seconds"] == scene["seconds"]
            and audit["warmup_seconds"] == scene["warmup"],
            "recorded window or warmup differs from scenario")
    seconds = (stamps[-1]-stamps[0])/1e9
    require(abs(seconds-scene["seconds"]) <= .01*scene["seconds"],
            "actual window differs from planned duration by over 1%")
    target = scene["target_fps"]
    target_ticks = round(1e9/(target*period)) if target > 0 else 0
    require(target_ticks > 0 and abs(1e9/(target_ticks*period)-target) < .1,
            "target is not an integer display cadence")
    state = dict(re.findall(r"(\w+)=([^\s]+)", audit["present_state"]))
    require(state["backend"] == backend, "presenter and actual swap route disagree")
    require(abs(scene["panel_hz"] - 1e9/period) < .1 and
            audit["options"]["enableVsync"] == str(scene["vsync"]).lower(),
            "actual display policy differs from scenario")
    observed_size = re.search(r"\bsize=(\d+)x(\d+)", audit["display_mode"])
    require(observed_size and list(map(int, observed_size.groups())) == scene["resolution"],
            "observed display resolution differs from scenario")

    if backend == "swappy":
        require(state["reason"] == "exclusive_interval_zero" and
                int(state["vblanks"]) == target_ticks and
                abs(int(state["target_ns"])-period*target_ticks) <= target_ticks,
                "unverified Swappy pacing target")
    else:
        game_owns = state["reason"] in ("game_owns_limiter", "system_build")
        vsync_off = (not scene["vsync"] and state["reason"] == "vsync_disabled"
                     and state["interval"] == "0")
        require(game_owns or vsync_off, "unverified game-owned EGL route")

    game_cap = int(audit["options"]["maxFps"])
    protocol = scene.get("limiter_protocol", "legacy")
    require(protocol in ("legacy", "same_frame"), "unknown game limiter protocol")
    expected_cap = 260 if protocol == "legacy" and backend == "swappy" else target
    require(game_cap == expected_cap, "Minecraft cap and expected pacing owner disagree")
    submissions = audit_submissions(rates, backend, game_cap, protocol)
    gaps = sorted(b-a for a, b in zip(stamps, stamps[1:]))
    fps, low, _ = render_rates(stamps)

    require(low is not None, "need at least 100 actual presentation intervals for display 1% low")
    hist = cadence(stamps, period, target_ticks)["interval_counts_by_vblanks"]
    stamp_set = set(stamps)
    queue_to_display = []

    for frame in rates["frame_timeline"]["frames"]:
        if frame.get("surfaceflinger_exact_present_match"):
            present = frame["timestamps"]["display_present"]["monotonic_ns"]
            queue = frame["queue_buffer_complete_monotonic_ns"]
            require(present in stamp_set and present >= queue,
                    "invalid same-frame queue-to-display match")
            queue_to_display.append(present-queue)

    require(queue_to_display, "no queue completion could be linked to its actual presentation")
    queue_to_display.sort()
    metrics = {"display_fps": fps, "one_tick_percent": 100*hist.get(1,0)/len(gaps),
               "target_ticks_percent": 100*hist.get(target_ticks,0)/len(gaps),
               "display_p95_ms": gaps[math.ceil(.95*len(gaps))-1]/1e6,
               "display_p99_ms": gaps[math.ceil(.99*len(gaps))-1]/1e6, "display_1pct_low_fps": low,
               "queue_to_display_p95_ms": queue_to_display[
                   math.ceil(.95*len(queue_to_display))-1]/1e6}
    manifest = audit["build"]["frame_baseline"]
    options_path = folder.parent / f"{folder.name}-preflight" / "options.txt"
    options_hash = None

    if options_path.exists():
        lines = sorted(s for s in options_path.read_text().splitlines()
                       if not s.startswith("maxFps:"))
        options_hash = hashlib.sha256("\n".join(lines).encode()).hexdigest()

    context = {"serial": audit["serial"], "device": audit["device"], "package": audit["package"],
               "activity": audit["activity"], "scenario": {k: scene[k] for k in SCENE},
               "options_except_cap": {k: v for k,v in audit["options"].items() if k != "maxFps"},
               "preflight_options_except_cap_sha256": options_hash,
               "trace_config_sha256": hashlib.sha256(
                   (folder / "trace.pbtxt").read_bytes()).hexdigest(),
               "refresh_period_ns": period, "target_ticks": target_ticks,
               "limiter_protocol": protocol,
               "probe_flags": {k: manifest[k] for k in (
                   "frame_timeline", "qa_host_frame_context", "qa_frame_lifecycle")}}

    return {"capture": str(folder), "backend": backend, "context": context,
            "ro_serialno_sha256": audit.get("ro_serialno_sha256"),
            "apk_sha256": audit["build"]["apk_sha256"], "native_sha256": manifest["native_sha256"],
            "actual_window_monotonic_ns": [stamps[0],stamps[-1]], "seconds": seconds,
            "intervals": len(gaps),
            "intervals_by_ticks": hist, "exact_queue_to_display_frames": len(queue_to_display),
            "thermal": thermal_window(folder, rates["window_boot_ns"]), "metrics": metrics,
            **submissions}


def device_identity_evidence(reference, candidate):
    left, right = (run.get("ro_serialno_sha256") for run in (reference, candidate))
    for digest in (left, right):
        require(digest is None or re.fullmatch(r"[0-9a-f]{64}", digest),
                "invalid ro.serialno digest in capture")

    if left and right:
        require(left == right, "stable device identities differ")
        return "ro.serialno SHA-256"

    ref_serial, test_serial = (run["context"]["serial"] for run in (reference, candidate))

    # A legacy USB selector can be the hardware serial itself. Its hash gives
    # positive evidence even when the newer capture used a wireless endpoint.
    if left or right:
        legacy_serial = test_serial if left else ref_serial
        if hashlib.sha256(legacy_serial.encode()).hexdigest() == (left or right):
            return "legacy ADB serial matches ro.serialno SHA-256"

    require(ref_serial == test_serial, "cannot match legacy device with a different ADB endpoint")

    return "legacy ADB endpoint and recorded device metadata"


def compare(reference, candidate, max_temp_delta=None, allowed_native_changes=()):
    for key, value in reference["context"].items():
        if key == "serial":
            continue
        other = candidate["context"][key]
        equal = abs(value-other) <= 1 if key == "refresh_period_ns" else value == other
        require(equal, f"incompatible captures: {key} differs")

    require(candidate["backend"] == "swappy", "candidate must have the Swappy handoff")

    if (reference["context"].get("limiter_protocol") == "same_frame"
            and reference["backend"] == "system-egl"):
        require(reference["apk_sha256"] == candidate["apk_sha256"],
                "same-frame owner comparison requires the same QA APK")

    a, b = reference["actual_window_monotonic_ns"], candidate["actual_window_monotonic_ns"]
    require(a[1] <= b[0] or b[1] <= a[0], "same capture window or overlapping measurements")
    identity = device_identity_evidence(reference, candidate)
    at, bt = reference["thermal"], candidate["thermal"]
    require(at["limits"] == bt["limits"], "different loaded stability criteria")
    delta_c = {k: bt["mean_c"][k]-at["mean_c"][k] for k in TEMPERATURES}
    if max_temp_delta:
        for k, limit in zip(TEMPERATURES, max_temp_delta):
            require(math.isfinite(limit) and limit >= 0 and abs(delta_c[k]) <= limit,
                    f"{k} pair difference outside requested temperature limit")

    libs = set(reference["native_sha256"]) | set(candidate["native_sha256"])
    changed = sorted(k for k in libs
                     if reference["native_sha256"].get(k) != candidate["native_sha256"].get(k))
    allowed = {"libswappy.so", "libbamboo_game.so"}

    for library in allowed_native_changes:
        require(re.fullmatch(r"lib[\w.+-]+\.so", library) and library in libs,
                f"expected a literal native library name present in a manifest: {library}")
        allowed.add(library)

    unexpected = sorted(set(changed)-allowed)
    require(not unexpected, f"unexpected native payload change: {unexpected}")
    delta = {k: candidate["metrics"][k]-v for k,v in reference["metrics"].items()}

    return {"reference": reference, "candidate": candidate, "candidate_minus_reference": delta,
            "device_identity_evidence": identity, "allowed_native_changes": sorted(allowed),
            "changed_native_libraries": changed, "temperature_delta_c": delta_c,
            "temperature_differences_larger_than_within_run_drift_limits": [
                k for k in TEMPERATURES if abs(delta_c[k]) > at["limits"][k]],
            "interpretation": "Percentage deltas are percentage points. Temperatures are in-window "
                              "means. Each run passed its own loaded stability gate; absolute "
                              "temperatures can differ. A pair describes these runs only."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path,
                        help="game-capped system EGL or Swappy capture directory")
    parser.add_argument("candidate", type=Path,
                        help="Swappy capture directory with the game limiter handed off")
    parser.add_argument(
        "--trace-processor",
        help="re-read frames.pftrace with this trace_processor_shell; default uses rates.json")
    parser.add_argument("--allow-native-change", action="append", default=[], metavar="LIBRARY",
                        help="allow one additional native library to "
                             "differ, e.g. libMobileGL.so; repeat for more")
    parser.add_argument("--max-temp-delta-c", nargs=3, type=float, metavar=("CPU","GPU","BATTERY"),
                        help="optional allowable differences between "
                             "in-window temperature means (degrees C)")
    args = parser.parse_args()
    try:
        result = compare(summarize(args.reference, args.trace_processor),
                         summarize(args.candidate, args.trace_processor), args.max_temp_delta_c,
                         args.allow_native_change)
    except (OSError, ValueError, KeyError, TypeError, IndexError) as exc:
        parser.exit(2, f"Invalid pacing comparison: {exc}\n")

    json.dump(result, sys.stdout, indent=2, allow_nan=False)
    print()


if __name__ == "__main__":
    main()
