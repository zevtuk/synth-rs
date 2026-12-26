"""Qualification must detect proof drift and distinguish limits from success."""

import copy
import unittest

import qualify
from test_profiling import TRACE, checked


class QualificationTests(unittest.TestCase):
    def test_only_local_sweep_work_may_change(self):
        row = dict(status="pass", mapped_sha256="123", verdict="PASS")
        results = {k: (row.copy(), "sweep: gates local decisions 5 proof", checked(TRACE))
                   for k in qualify.VARIANTS}
        results["original"] = (row, "sweep: gates local decisions 9 proof", checked(TRACE))
        self.assertEqual(qualify.compare(results), "pass")
        for field in ("mapped_sha256", "verdict"):
            changed = copy.deepcopy(results)
            changed["both"][0][field] = "changed"
            with self.assertRaises(ValueError):
                qualify.compare(changed)
        results["both"][2][0]["queries"][0]["variables"] += 1
        with self.assertRaises(ValueError):
            qualify.compare(results)

    def test_unknown_requires_exact_failure(self):
        log = ("M10_PASS 4 bitblast 50 error\n"
               "M10_SAT 4 1 E_LIMIT 42 1 2 3 100001 4 5 6 7 8 9 1000000 100000 4000000\n"
               "error: E_LIMIT: bitblast verification: SAT unknown: max_conflicts exhausted; limits")
        row = qualify.limit_result(log, "max_conflicts")
        self.assertEqual(row["status"], "unknown")
        results = {k: (row.copy(), qualify.ordinary(log), None) for k in qualify.VARIANTS}
        self.assertEqual(qualify.compare(results), "unknown")
        results["sweep"][0]["conflicts"] -= 1
        with self.assertRaises(ValueError):
            qualify.compare(results)
        for bad in [log.replace("bitblast", "sweep"), log.replace("1000000", "9"),
                    log.replace("max_conflicts", "max_decisions"), log + " proof Equivalent",
                    log.replace("E_LIMIT", "E_MAP")]:
            with self.assertRaises(ValueError):
                qualify.limit_result(bad, "max_conflicts")
