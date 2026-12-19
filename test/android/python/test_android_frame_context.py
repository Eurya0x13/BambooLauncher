from collections import Counter
import unittest

from android_frame_context import game_work, stamp_event, swappy_wait, unique_gpu_links


class FrameContextTest(unittest.TestCase):
    def test_keeps_work_only_inside_complete_sampled_tick_on_the_same_thread(self):
        sampled = {"name": "BAMBOO_FWORK c=8", "tid": "12"}
        scope = {"name": "BAMBOO_MGL_DRIVER_DRAW", "tid": "12", "slice_id": "4", "start": "14",
                 "dur": "2"}
        frame = {"tid": 12, "id": 8, "events": [{"phase": "tick_begin", "monotonic_ns": 10},
                                                 {"phase": "tick_end", "monotonic_ns": 20}]}
        _, linked, unmatched, outside = game_work([sampled, scope, {**scope, "tid": "13"},
                                                   {**scope, "dur": "8"}, {**scope, "start": "23"}],
                                                  [frame], (10, 20))

        self.assertEqual([w["slice_id"] for w in linked[12, 8]], [4])
        self.assertEqual(unmatched, 2)
        self.assertEqual(outside, 1)

    def test_rejects_gpu_flow_when_a_second_cpu_source_has_another_owner(self):
        row = {"gpu_id": "8", "cpu_id": "4", "start": "100", "dur": "30",
               "submission_id": "42", "hw_queue_id": "[NULL]"}
        supported = unique_gpu_links([row], {4: (1, 2, 3)})
        self.assertEqual(supported[1, 2, 3][0]["driver_submission_id"], 42)
        self.assertFalse(
            unique_gpu_links([row, {**row, "cpu_id": "5"}], {4: (1, 2, 3), 5: (1, 2, 4)}))

    def test_waiter_return_is_distinct_from_stamp_visibility_and_buffer_release(self):
        key = (1, 2, 3)
        marks = {(*key, "reads_done"): [(60, 12, 50)]}
        release = stamp_event({"status": "observed", "monotonic_ns": 50}, marks, key, "reads_done")

        self.assertEqual((release["monotonic_ns"], release["first_visible_ns"]), (50, 60))
        frame = {"egl_frame_id": 8, "swap_begin_monotonic_ns": 30}
        args = Counter({7: 1, 8: 1}), {7: [(33, 15, 0x30F6, 28)]}, {8: [(12, 7, 29)]}
        wait = swappy_wait(frame, 12, {(1, 2)}, *args)

        self.assertEqual((wait["wait_return_ns"], wait["visible_in_trace_ns"]), (28, 33))
        self.assertEqual(swappy_wait(frame, 12, {(1, 2), (2, 3)}, *args)["status"],
                         "ambiguous_egl_binding")
