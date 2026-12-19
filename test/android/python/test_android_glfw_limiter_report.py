import unittest

from android_glfw_limiter_report import analyze


def capture():
    # The first interval misses its deadline in game/render work. On the second
    # interval an event wakes a timed wait, then vanilla waits again and returns late.
    rates = {"egl_swaps_in_swappy": 0, "submit_fps": 55.4, "display_fps": 55.1,
             "window_monotonic_ns": [0, 100_000_000], "frame_timeline": {"frames": []},
             "host_frame_timeline": {"game_frames": [], "attempts": [], "scopes": []}}
    host = rates["host_frame_timeline"]
    ret = 5_000_000

    for i, (entry_us, return_us) in enumerate([(100, 100), (2000, 2000), (-4000, 100)]):
        if i:
            ret += round(1e9 / 60) + return_us * 1000

        begin = ret - (5_000_000 if i == 2 else 2_000_000)
        queue = begin + 500_000
        events = [{"phase": phase, "value": value, "monotonic_ns": at} for phase, value, at in (
            ("tick_begin", None, begin), ("pacing_cap", 60, begin + 10),
            ("pacing_receipt", 0, queue + 10), ("fps_limit", 60, queue + 20),
            ("limiter_entry_us", entry_us, ret), ("limiter_return_us", return_us, ret + 10),
            ("tick_end", None, ret + 20))]

        host["game_frames"].append({"id": i, "host_attempt_ids": [i], "events": events})
        host["attempts"].append({"id": i, "game_frame_id": i, "result": "ok",
                                 "native_attempts": [{"submission_sequence": i}]})
        rates["frame_timeline"]["frames"].append({"submission_sequence": i, "host_attempt_id": i,
            "queue_buffer_complete_monotonic_ns": queue, "swap_succeeded": True,
            "queue_buffer_completions": 1})

    host["scopes"] = [{"event": "wait", "start_monotonic_ns": ret - a, "end_monotonic_ns": ret - b}
                      for a, b in [(3_000_000, 2_000_000), (1_000_000, 100)]]

    return rates


class TestLimiterReport(unittest.TestCase):
    def test_paired_offsets_reconstruct_game_clock_with_a_repeated_wait(self):
        report = analyze(capture(), 60)
        self.assertEqual(report["matched_intervals"], 2)
        self.assertEqual(report["glfw_wait_calls"], 2)
        self.assertEqual(report["multi_wait_intervals"], 1)
        self.assertEqual(report["entry_already_late_ms_per_interval"], 1)
        self.assertEqual(report["waited_then_late_ms_per_interval"], .05)
        self.assertAlmostEqual(report["reconstructed_game_fps"], 1000 / (1000 / 60 + 1.05))
        self.assertAlmostEqual(report["return_marker_minus_reconstructed_us_per_interval"], 0,
                               places=3)
        self.assertEqual(report["whole_window_display_fps"], 55.1)

    def test_missing_native_wait_is_rejected(self):
        rates = capture()
        rates["host_frame_timeline"]["scopes"] = []
        with self.assertRaisesRegex(ValueError, "wait absent"):
            analyze(rates, 60)

    def test_an_unrelated_wait_cannot_be_charged_to_the_limiter(self):
        rates = capture()
        tick_begin = rates["host_frame_timeline"]["game_frames"][2]["events"][0]["monotonic_ns"]
        rates["host_frame_timeline"]["scopes"][0]["start_monotonic_ns"] = tick_begin + 1
        with self.assertRaisesRegex(ValueError, "outside the limiter"):
            analyze(rates, 60)

    def test_missing_tick_does_not_span_two_deadlines(self):
        rates = capture()
        del rates["host_frame_timeline"]["game_frames"][1]
        with self.assertRaisesRegex(ValueError, "gap"):
            analyze(rates, 60)

    def test_rejects_pacing_receipt_and_duplicate_enqueue(self):
        rates = capture()
        rates["frame_timeline"]["frames"][1]["queue_buffer_completions"] = 2

        with self.assertRaisesRegex(ValueError, "one native enqueue"):
            analyze(rates, 60)

        rates = capture()
        rates["host_frame_timeline"]["game_frames"][1]["events"][2]["value"] = 1

        with self.assertRaisesRegex(ValueError, "owner"):
            analyze(rates, 60)


if __name__ == "__main__":
    unittest.main()
