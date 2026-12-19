import unittest
from unittest.mock import patch

from android_pacing_handoff_check import check, check_trace


def frame_rows():
    rows, clock = [], 2.0
    for phase, count, offered, effective, paced in (
        ("30", 60, 30, 30, 1), ("60", 60, 60, 60, 1), ("90", 120, 90, 90, 0),
        ("120", 59, 120, 120, 1), ("post_swap_30", 1, 120, 30, 1),
        ("30_after_swap", 50, 30, 30, 1), ("unlimited", 60, 260, 260, 0),
        ("focus_30", 420, 30, 30, 1)
    ):
        for i in range(count):
            limited = effective < 260
            deadline = clock + 1 / effective if limited else float("nan")

            if limited:
                clock = deadline

            rows.append(dict(frame=len(rows), phase=phase, offered=offered, effective=effective,
                             paced=paced, waits=int(phase == "90"),
                             focused=int(phase != "focus_30" or i >= 3),
                             vanilla_deadline=deadline,
                             vanilla_clock=clock if limited else float("nan")))

    return rows


class LiveHandoffTest(unittest.TestCase):
    def test_late_change_and_unlimited_resume(self):
        summary = check(frame_rows(), require_focus_loss=True)
        self.assertEqual(summary["post_swap_30"]["game_wait_calls"], 0)
        self.assertEqual(summary["90"]["game_wait_calls"], 120)

    def test_first_refused_frame_uses_games_last_clock(self):
        rows = frame_rows()
        rows[120]["vanilla_deadline"] -= .01
        with self.assertRaisesRegex(ValueError, "wrong clock"):
            check(rows)

    def test_trace_requires_the_same_native_owner_and_exactly_one_queue(self):
        row = dict(begin_monotonic_ns=1000, end_monotonic_ns=2000, paced=1, waits=0)
        clocks = [dict(offset=5, start_ts=0, end_ts=3000)]
        events = [dict(ts=1100, dur=500, name="eglSwapBuffers", via_swappy=1),
                  dict(ts=1120, dur=200, name="queueBuffer", via_swappy=1)]

        with patch("android_pacing_handoff_check.query",
                   side_effect=[[], clocks, [{"utid": 9}], events]):
            self.assertEqual(check_trace([row], "trace", "processor")["queues"], 1)

        for invalid in (events + [events[1]], [dict(events[0], via_swappy=0), events[1]]):
            with patch("android_pacing_handoff_check.query",
                       side_effect=[[], clocks, [{"utid": 9}], invalid]):
                with self.assertRaisesRegex(ValueError, "disagrees"):
                    check_trace([row], "trace", "processor")

    def test_truncated_trace_is_rejected(self):
        row = dict(begin_monotonic_ns=1000, end_monotonic_ns=2000, paced=1, waits=0)
        with patch("android_pacing_handoff_check.query",
                   side_effect=[[], [dict(offset=0, start_ts=0, end_ts=1999)]]):
            with self.assertRaisesRegex(ValueError, "does not cover"):
                check_trace([row], "trace", "processor")

    def test_duplicate_wait_and_missing_samples_fail(self):
        rows = frame_rows()
        rows[299]["waits"] = 1

        with self.assertRaisesRegex(ValueError, "duplicate wait"):
            check(rows)

        with self.assertRaisesRegex(ValueError, "830"):
            check(rows[:-1])
