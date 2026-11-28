import unittest

from android_swappy_fence_evidence import original_slot


class OriginalSlotTest(unittest.TestCase):
    def test_skips_elapsed_slot_and_excludes_predictions_after_check(self):
        row = dict(next_composition_ns=40_000_000, composition_interval_ns=8_000_000,
                   composition_to_present_ns=8_000_000, original_target_ns=48_000_000,
                   first_check_ns=38_000_000)
        original_slot(row, [(56_000_000, 48_000_000, 10, 39_000_000)], [56_000_000])
        self.assertEqual(row["egl_slot_present_ns"], 56_000_000)
        self.assertNotIn("deadline_ns", row)

    def test_observed_readiness_is_separate_from_shifted_queue_estimate(self):
        row = dict(next_composition_ns=40_000_000, composition_interval_ns=8_000_000,
                   composition_to_present_ns=8_000_000, original_target_ns=47_000_000,
                   first_check_ns=32_000_000, previous_present_ns=40_000_000,
                   actual_present_ns=56_000_000, worker_return_ns=36_000_000,
                   queue_ns=41_000_000, last_retry_ns=39_000_000,
                   acquire_ns=39_000_000, sent_target_ns=55_000_000)
        original_slot(row, [(48_010_000, 39_990_000, 5, 30_000_000)], [48_010_000])
        self.assertTrue(row["missed_original_slot"])
        self.assertTrue(row["request_excludes_slot"])
        self.assertFalse(row["ready_and_queued"])
        self.assertEqual(row["modeled_slack_ns"], 990_000)
