import unittest

from android_swappy_recheck import worker_residual


class RecheckTest(unittest.TestCase):
    def test_worker_can_have_started_before_the_failed_check(self):
        workers = [(5, 25), (28, 70)]
        self.assertEqual(worker_residual(workers, [25, 70], 4, 15, 20, 45, 50), 20)
        self.assertEqual(worker_residual(workers, [25, 70], 4, 15, 30, 45, 50), 15)

    def test_worker_from_an_earlier_swap_requires_another_completion(self):
        workers = [(1, 16), (18, 27)]
        self.assertEqual(worker_residual(workers, [16, 27], 4, 15, 20, 45, 50), 18)
        self.assertIsNone(worker_residual(workers[:1], [16], 4, 15, 20, 45, 50))

    def test_missing_late_or_out_of_order_completions(self):
        for workers, miss, start, end, swap in [
            ([], 15, 20, 45, 50), ([(5, 15)], 15, 20, 45, 50),
            ([(20, 46)], 15, 20, 45, 50), ([(16, 20)], 15, 10, 45, 50),
        ]:
            with self.subTest(workers=workers, start=start):
                self.assertIsNone(
                    worker_residual(workers, [w[1] for w in workers], 4, miss, start, end, swap))
