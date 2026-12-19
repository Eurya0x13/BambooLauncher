import unittest
from unittest.mock import patch

from android_frame_report import (
    measure_buffer_queue, summarize_frame_timeline, summarize_host_timeline, summarize_queue_track,
)


FIRST = 1_000_000
OFFSET = 8_000
PERIOD = 100


def row(name, elapsed, kind="frame-marker"):
    return {"name": name, "stamp": str(FIRST + OFFSET + elapsed), "kind": kind}


class FrameTimelineTest(unittest.TestCase):
    def test_host_attempts_keep_unsubmitted_frames_and_exact_native_links(self):
        def scope(name, start, end, slice_id=None, host_id=None, kind="host-scope"):
            return dict(row(name, start, kind), end_stamp=str(FIRST + OFFSET + end),
                        slice_id=slice_id, host_id=host_id, tid=12)

        markers = [
            scope("BAMBOO_FHOST_SWAP g=2 i=1 c=41", 10, 40, 7),
            scope("BAMBOO_FHOST_EGL bridge=mobilegl", 12, 35, 8, 7),
            scope("BAMBOO_FHOST_RET g=2 result=ok", 39, 39, 9, 7),
            scope("BAMBOO_FHOST_WAIT", 45, 58, 10),
            scope("S", 37, 58, kind="host-state"),
            scope("Running", 58, 65, kind="host-state"),
            scope("BAMBOO_FHOST_SWAP g=2 i=1", 70, 88, 11),
            scope("BAMBOO_FHOST_SURFACE", 75, 87, 12, 11),
            scope("BAMBOO_FHOST_RET g=3 result=discarded", 87, 87, 13, 11),
            scope("BAMBOO_FHOST_SWAP g=3 i=0", 103, 115, 14),
            scope("BAMBOO_FGAME c=41 k=tick_begin v=0", -5, -5, kind="game-mark"),
            scope("BAMBOO_FGAME c=41 k=fps_limit v=120", 45, 45, kind="game-mark"),
            scope("BAMBOO_FGAME c=42 k=tick_begin v=0", 64, 64, kind="game-mark"),
        ]
        native_markers = [
            dict(row("BAMBOO_FSWAP g=2 b=1 s=1 f=10", 15), host_id="7"),
            dict(row("BAMBOO_FSWAP g=2 b=1 s=2 f=10", 28), host_id="7"),
            dict(row("BAMBOO_FSWAP g=3 b=2 s=3 f=10", 105), host_id="[NULL]"),
        ]
        native = summarize_frame_timeline(
            native_markers, [FIRST, FIRST + 130], PERIOD, OFFSET, None)
        host = summarize_host_timeline(markers, native["frames"], FIRST, FIRST + 130, OFFSET)
        first, discarded, incomplete = host["attempts"]

        self.assertEqual([x["submission_sequence"] for x in first["native_attempts"]], [1, 2])
        self.assertEqual(discarded["result"], "discarded")
        self.assertEqual(discarded["native_attempts"], [])
        self.assertEqual(discarded["between_swaps"]["thread_state_ns"], {"S": 18, "Running": 7})
        self.assertEqual(discarded["between_swaps"]["thread_state_unobserved_ns"], 5)
        self.assertTrue(incomplete["between_swaps"]["same_surface_generation"])
        self.assertIsNone(incomplete["result"])
        self.assertEqual(incomplete["native_attempts"], [])
        self.assertEqual(host["scopes"][0]["egl_bridge"], "mobilegl")
        self.assertIsNone(host["scopes"][1]["host_attempt_id"])
        game_frame, unsubmitted = host["game_frames"]
        self.assertEqual(game_frame["host_attempt_ids"], [7])
        self.assertEqual(game_frame["events"][0]["monotonic_ns"], FIRST - 5)
        self.assertEqual(game_frame["events"][1]["value"], 120)
        self.assertEqual(unsubmitted["host_attempt_ids"], [])

    def test_native_attempt_identity_and_explicit_target(self):
        markers = [
            row("BAMBOO_FCAP g=1 b=7 m=63 why=ready", -10),
            row("BAMBOO_FSWAP g=1 b=7 s=21 f=3", 20),
            row("BAMBOO_FSWAP g=1 b=7 s=21 f=3", 60, "frame-queue"),
            row(f"BAMBOO_FBEGIN g=1 b=7 s=21 t={FIRST + 22}", 70),
            row(f"BAMBOO_FRET g=1 b=7 s=21 ok=1 e=12288 t={FIRST + 65}", 71),
            row(f"BAMBOO_FTARGET g=1 b=7 s=21 t={FIRST + 100} d={FIRST + 50}", 72),
            row(f"BAMBOO_FTS g=1 b=7 s=21 k=gpu t={FIRST + 80}", 310),
            row(f"BAMBOO_FTS g=1 b=7 s=21 k=latch t={FIRST + 55}", 310),
            row("BAMBOO_FTS g=1 b=7 s=21 k=comp_gpu t=0", 311),
            row(f"BAMBOO_FTS g=1 b=7 s=21 k=present t={FIRST + 300}", 312),
            row("BAMBOO_FSWAP g=1 b=7 s=22 f=4", 100),
            row(f"BAMBOO_FRET g=1 b=7 s=22 ok=0 e=12301 t={FIRST + 113}", 114),
            row("BAMBOO_FSWAP g=1 b=7 s=23 f=4", 130),
            row(f"BAMBOO_FRET g=1 b=7 s=23 ok=1 e=12288 t={FIRST + 150}", 151),
            row("BAMBOO_FTS g=1 b=7 s=23 k=present t=-2", 610),
        ]
        displayed = [FIRST, FIRST + 100, FIRST + 300, FIRST + 600]
        timeline = summarize_frame_timeline(markers, displayed, PERIOD, OFFSET, 2)
        success, failure, pending = timeline["frames"]

        self.assertEqual(success["swap_begin_monotonic_ns"], FIRST + 22)
        self.assertEqual(success["queue_buffer_complete_monotonic_ns"], FIRST + 60)
        self.assertTrue(success["surfaceflinger_exact_present_match"])
        self.assertEqual(success["timestamps"]["first_composition_gpu_finished"]["status"],
                         "hardware_composition")
        self.assertFalse(failure["swap_succeeded"])
        self.assertEqual(failure["egl_error"], 12301)
        self.assertEqual(failure["timestamps"]["display_present"]["status"], "unavailable")
        self.assertEqual(pending["timestamps"]["display_present"]["status"], "pending")
        self.assertEqual(timeline["summary"]["explicit_present_target"]["late_frames"], 1)
        self.assertEqual(timeline["summary"]["composition_deadline"]["comparable_frames"], 1)
        self.assertEqual(timeline["cadence"]["interval_counts_by_vblanks"], {1: 1, 2: 1, 3: 1})
        self.assertEqual(timeline["cadence"]["intervals_at_least_two_vblanks"], 2)
        self.assertEqual(timeline["cadence"]["intervals_above_target"], 1)
        summary = timeline["summary"]
        self.assertEqual(summary["queue_completion_to_present_ns"],
                         {"eligible_frames": 1, "samples": 1, "end_before_queue_completion": 0,
                          "median": 240, "p95": 240})
        self.assertEqual(summary["queue_completion_to_latch_ns"],
                         {"eligible_frames": 1, "samples": 0, "end_before_queue_completion": 1,
                          "median": None, "p95": None})

    def test_missing_or_ambiguous_evidence_does_not_join_other_frames(self):
        markers = [
            row("BAMBOO_FCAP g=1 b=7 m=0 why=extension", 0),
            row("BAMBOO_FSWAP g=1 b=7 s=21 f=-", 10),
            row("BAMBOO_FSWAP g=1 b=7 s=21 f=-", 25, "frame-queue"),
            row("BAMBOO_FSWAP g=1 b=7 s=21 f=-", 30, "frame-queue"),
            row("BAMBOO_FSWAP g=1 b=8 s=22 f=3", 35),
            row(f"BAMBOO_FTS g=1 b=7 s=22 k=present t={FIRST + 100}", 105),
            row("BAMBOO_FRET g=1 b=8 s=22 ok=1 e=12288 t=-1", 41),
            row(f"BAMBOO_FTS g=1 b=8 s=22 k=req t={FIRST + 40}", 90),
            row("BAMBOO_FDROP g=1 b=8 s=22 why=retired", 110),
        ]
        timeline = summarize_frame_timeline(markers, [FIRST, FIRST + 100], PERIOD, OFFSET, None)
        first, second = timeline["frames"]

        self.assertIsNone(first["egl_frame_id"])
        self.assertEqual(first["timestamps"]["display_present"]["status"], "unsupported")
        self.assertIsNone(first["queue_buffer_complete_monotonic_ns"])
        self.assertEqual(second["timestamp_poll_end_reason"], "retired")
        self.assertTrue(second["swap_succeeded"])
        self.assertIsNone(second["swap_return_monotonic_ns"])
        self.assertEqual(second["timestamps"]["display_present"]["status"], "unavailable")
        self.assertEqual(timeline["summary"]["source"], "surfaceflinger_aggregate")
        self.assertEqual(timeline["summary"]["surfaceflinger_exact_present_matches"], 0)
        self.assertIsNone(timeline["summary"]["explicit_present_target"]["late_frames"])


def counter_track(track_id, samples, source="window",
                  name="QueuedBuffer - VRI[GameActivity]#2BLAST#2"):
    return [
        {"track_id": str(track_id), "ts": str(stamp), "value": str(depth),
         "pid": "10", "name": name, "source": source}
        for stamp, depth in samples
    ]


class QueueOccupancyTest(unittest.TestCase):
    def test_integrates_depth_by_time_and_clips_at_window_edges(self):
        rows = counter_track(2, [(95, 1), (104, 2), (105, 3), (107, 0), (110, 1), (115, 3)])
        measured = summarize_queue_track(rows, 100, 112, 20)
        self.assertEqual(measured["state"], "observed")
        self.assertEqual(measured["coverage_ratio"], 1)
        self.assertEqual(measured["time_at_depth_ns"], {0: 3, 1: 6, 2: 1, 3: 2})
        self.assertEqual(measured["mean_buffers"], 14 / 12)
        self.assertEqual(measured["p95_buffers"], 3)
        self.assertEqual(measured["at_least_two_ratio"], 3 / 12)
        self.assertEqual(measured["longest_at_least_two_ns"], 3)
        self.assertEqual(measured["longest_empty_ns"], 3)
        self.assertEqual(measured["intervals"][0],
                         {"start_monotonic_ns": 80, "end_monotonic_ns": 84, "buffers": 1})

    def test_partial_tracks_do_not_fill_missing_sample_time(self):
        rows = counter_track(1, [(92, 0), (99, 1)]) + counter_track(2, [(104, 2), (108, 3)])
        measured = summarize_queue_track(rows, 100, 110, 0)
        self.assertEqual(measured["state"], "partial_window")
        self.assertEqual(measured["track_id"], 2)
        self.assertEqual(measured["coverage_ratio"], 0.4)
        self.assertEqual(measured["time_at_depth_ns"], {2: 4})

    def test_ambiguous_active_tracks_and_nonoccupancy_values_are_not_used(self):
        first = counter_track(1, [(99, 1), (107, 2)])
        second = counter_track(2, [(105, 2), (113, 1)])
        self.assertEqual(summarize_queue_track(first + second, 100, 110, 0)["state"],
                         "ambiguous_tracks")

        for depth in (-1, 1.5, "[NULL]"):
            malformed = counter_track(1, [(99, depth), (107, 2)])
            self.assertEqual(summarize_queue_track(malformed, 100, 110, 0)["state"],
                             "invalid_counter")

    @patch("android_frame_report.query")
    def test_generation_conflict_hides_window_track_but_keeps_exact_surfaceflinger_track(self,
            query):
        window = counter_track(1, [(99, 1), (111, 2)])
        consumer = counter_track(
            2, [(99, 0), (111, 1)], "surfaceflinger", "BufferTX - package/.GameActivity#8")
        query.return_value = window + consumer
        measured = measure_buffer_queue(
            "perfetto", "trace", 10, "package/.GameActivity#8", 100, 110, 0, [2, 3])

        self.assertEqual(measured["window_blast_occupancy"]["state"],
                         "ambiguous_surface_generations")
        self.assertEqual(measured["surfaceflinger_buffer_transactions"]["state"], "observed")
        args = query.call_args.args
        self.assertIn("p.pid = 10", args[2])
        self.assertIn("BufferTX - package/.GameActivity#8", args[2])


if __name__ == "__main__":
    unittest.main()
