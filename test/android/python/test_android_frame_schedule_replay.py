import unittest

from android_frame_schedule_replay import Candidate, Plan, glfw_inputs, replay


MS = 1_000_000


def frame(sequence, at, binding=1):
    return {
        "surface_generation": 1, "surface_binding": binding, "submission_sequence": sequence,
        "egl_frame_id": sequence, "host_attempt_id": sequence, "swap_begin_monotonic_ns": at * MS,
        "queue_buffer_complete_monotonic_ns": 19 * MS, "surfaceflinger_exact_present_match": True,
        "timestamps": {"rendering_complete": {"monotonic_ns": 21 * MS},
                       "display_present": {"monotonic_ns": 25 * MS}},
    }


def plan(at, deadline, revision=1, period=8):
    return Plan(at * MS, revision, deadline * MS, period * MS, 5 * MS)


def slot(issued, token, deadline, revision=1):
    return Candidate(issued * MS, revision, token, deadline * MS, (deadline + 5) * MS)


class FixedCadenceTest(unittest.TestCase):
    def test_keeps_cadence_after_a_miss_without_consulting_future_feedback(self):
        frames = [frame(1, 11), frame(2, 19), frame(3, 46)]
        plans = {(1, 1, 1): [plan(10, 20)], (1, 1, 2): [plan(18, 28)], (1, 1, 3): [plan(45, 44)]}
        candidates = [slot(9, 1, 20), slot(17, 2, 28), slot(17, 3, 36),
                      slot(44, 4, 44), slot(46, 5, 52)]
        first, second, third = replay(
            frames, {i: 1 for i in (1, 2, 3)}, plans, candidates, 8 * MS, 2, 0)["decisions"]

        self.assertEqual((first["candidate_vsync_id"], second["candidate_vsync_id"]), (1, 3))
        self.assertFalse(first["recorded_queue_and_render_complete_by_deadline"])
        self.assertTrue(first["recorded_present_in_candidate_time_window"])
        self.assertEqual(third["decision"], "no_eligible_slot")

    def test_filters_revision_surface_clock_and_uses_earlier_cutoff(self):
        frames = [frame(1, 20), frame(2, 22, binding=2)]
        plans = {(1, 1, 1): [plan(19, 20)], (1, 2, 2): [plan(21, 28, revision=2)]}
        late_deadline = Candidate(18 * MS, 1, 1, 20 * MS + 500_000, 25 * MS)
        candidates = [late_deadline, slot(20, 2, 28), slot(20, 3, 29, revision=2),
                      slot(20, 4, 28, revision=2)]
        first, second = replay(frames, {1: 1, 2: 1}, plans, candidates, 8 * MS, 2,
                               1 * MS)["decisions"]

        self.assertEqual(first["decision_cutoff_monotonic_ns"], 20 * MS)
        self.assertEqual(second["candidate_vsync_id"], 4)
        rejected, _ = replay(frames, {1: 1, 2: 1}, plans, candidates, 8 * MS, 2,
                             1_001_000)["decisions"]
        self.assertEqual(rejected["decision"], "no_eligible_slot")

    def test_declines_missing_conflicting_or_late_inputs(self):
        frames = [frame(i, 20) for i in range(1, 6)]
        plans = {(1, 1, 2): [plan(19, 20)] * 2, (1, 1, 3): [plan(19, 20)],
                 (1, 1, 4): [plan(21, 30)], (1, 1, 5): [plan(19, 20, period=16)]}
        result = replay(frames, {1: 1, 2: 1, 3: 0, 4: 1, 5: 1}, plans, [], 8 * MS, 1, 0)

        self.assertEqual([r["decision"] for r in result["decisions"]],
                         ["missing_egl_timing", "ambiguous_egl_timing",
                          "vsync_interval_unavailable_or_not_one",
                          "egl_timing_after_swap_entry", "display_period_mismatch"])

    def test_divided_cadence_reanchors_to_each_observed_slot(self):
        frames = [frame(1, 20), frame(2, 36), frame(3, 53)]
        deadlines = [20 * MS, 36 * MS + 750_000, 53 * MS + 500_000]
        plans = { (1, 1, i): [Plan(f["swap_begin_monotonic_ns"] - MS, 1, deadline, 8 * MS, 5 * MS)]
                  for i, (f, deadline) in enumerate(zip(frames, deadlines), 1) }
        candidates = [Candidate(deadline - 2 * MS, 1, i, deadline, deadline + 5 * MS)
                      for i, deadline in enumerate(deadlines, 1)]
        result = replay(frames, {1: 1, 2: 1, 3: 1}, plans, candidates, 8 * MS, 2, 0)

        self.assertEqual([r["candidate_vsync_id"] for r in result["decisions"]], [1, 2, 3])

    def test_glfw_uses_the_completed_game_frame_and_previous_egl_prediction(self):
        period = 8_333_333
        current = frame(2, 19)
        attempt = {"id": 2, "tid": 3, "game_frame_id": 2, "surface_generation_at_entry": 1,
                   "native_attempts": [current], "start_monotonic_ns": 18 * MS}
        previous_game = {"id": 1, "tid": 3, "events": [
            {"phase": "fps_limit", "value": 30, "monotonic_ns": 13 * MS},
            {"phase": "tick_end", "monotonic_ns": 14 * MS},
        ]}
        current_game = {"id": 2, "tid": 3, "events": [
            {"phase": "draw_ready", "monotonic_ns": 17 * MS},
            {"phase": "fps_limit", "value": 120, "monotonic_ns": 23 * MS},
        ]}
        report = {"host_frame_timeline": {
            "attempts": [attempt], "game_frames": [previous_game, current_game]},
                  "frame_timeline": {"frames": [current]}}
        known = Plan(12 * MS, 1, 20 * MS, period, 5 * MS)
        later = Plan(19 * MS, 2, 20 * MS, period, 5 * MS)
        plans = {(1, 1, 1): [known], (1, 1, 2): [later]}
        inputs = glfw_inputs(report, plans, period)

        self.assertIs(inputs[1, 1, 2].plan, known)
        result = replay([current], {2: 1}, plans, [slot(17, 1, 20)], period, 1, 0, inputs)
        decision, = result["decisions"]
        self.assertEqual(decision["prior_game_fps"], 30)
        self.assertEqual(decision["target_vblanks"], 4)
        self.assertEqual(decision["candidate_vsync_id"], 1)
        self.assertEqual(decision["native_revalidation"], "prediction_changed")


if __name__ == "__main__":
    unittest.main()
