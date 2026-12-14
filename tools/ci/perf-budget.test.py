#!/usr/bin/env python3
"""Tests of tools/ci/perf-budget.py's decisions (no server started).

Run: python3 tools/ci/perf-budget.test.py
"""

import importlib.util
import sys
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location("perf_budget", Path(__file__).with_name("perf-budget.py"))
assert _spec and _spec.loader
pb = importlib.util.module_from_spec(_spec)
sys.modules["perf_budget"] = pb  # dataclasses look their module up here
_spec.loader.exec_module(pb)


def sample(startup=300.0, idle=20 * 1024, peak=24 * 1024, cpu=0.2):
    return pb.Sample(startup_ms=startup, idle_rss_kib=idle, peak_rss_kib=peak, cpu_s=cpu)


class Compare(unittest.TestCase):
    def test_same_numbers_are_not_a_regression(self):
        r = pb.compare([100, 100, 100], [100, 100, 100], 1.10, 25)
        self.assertFalse(r["regression"])
        self.assertEqual(r["rounds_over"], 0)

    def test_clear_regression_in_every_round(self):
        r = pb.compare([300, 310, 305], [400, 420, 410], 1.10, 25)
        self.assertTrue(r["regression"])
        self.assertEqual(r["rounds_over"], 3)

    def test_big_ratio_under_the_floor_is_noise(self):
        # +50 % but only +5 ms: below the floor, not a regression.
        r = pb.compare([10, 10, 10], [15, 15, 15], 1.10, 25)
        self.assertFalse(r["regression"])

    def test_one_slow_round_out_of_five_is_noise(self):
        r = pb.compare([300] * 5, [300, 300, 900, 300, 300], 1.10, 25)
        self.assertFalse(r["regression"])
        self.assertEqual(r["rounds_over"], 1)

    def test_majority_of_rounds_needed(self):
        r = pb.compare([300] * 5, [400, 400, 400, 300, 300], 1.10, 25)
        self.assertTrue(r["regression"])

    def test_zero_base_does_not_crash(self):
        r = pb.compare([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.10, 0.03)
        self.assertFalse(r["regression"])
        r = pb.compare([0.0, 0.0, 0.0], [0.5, 0.5, 0.5], 1.10, 0.03)
        self.assertTrue(r["regression"])
        self.assertIsNone(r["median_ratio"])

    def test_unequal_rounds_are_refused(self):
        with self.assertRaises(ValueError):
            pb.compare([1, 2], [1], 1.1, 0)


class Budget(unittest.TestCase):
    def test_within_budget(self):
        self.assertEqual(pb.budget_failures([sample()] * 3), [])

    def test_slow_start(self):
        failures = pb.budget_failures([sample(startup=1500)] * 3)
        self.assertEqual(len(failures), 1)
        self.assertIn("start-up", failures[0])

    def test_the_limit_itself_fails(self):
        failures = pb.budget_failures([sample(startup=pb.BUDGET_STARTUP_MS)] * 7)
        self.assertEqual(len(failures), 1)
        self.assertIn("start-up", failures[0])
        failures = pb.budget_failures([sample(idle=pb.BUDGET_IDLE_RSS_KIB)] * 7)
        self.assertEqual(len(failures), 1)
        self.assertIn("idle RAM", failures[0])

    def test_under_the_budget_at_rest(self):
        self.assertEqual(pb.budget_failures([sample(idle=40 * 1024)] * 3), [])

    def test_heavy_at_rest(self):
        failures = pb.budget_failures([sample(idle=51 * 1024)] * 3)
        self.assertEqual(len(failures), 1)
        self.assertIn("idle RAM", failures[0])

    def test_median_ignores_one_outlier(self):
        self.assertEqual(pb.budget_failures([sample(), sample(startup=5000), sample()]), [])


if __name__ == "__main__":
    unittest.main()
