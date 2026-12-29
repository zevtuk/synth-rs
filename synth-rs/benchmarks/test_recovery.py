"""Offline checks for the grouped recovery archive and the regression gates."""
import copy
import unittest

import qor
import recovery


class RecoveryTests(unittest.TestCase):
    def test_improves_verified_mappings_with_bounded_extra_work(self):
        report = recovery.archive("group-recovery-reference.json")
        self.assertEqual(report["p5"], recovery.archive("runtime-reference.json")["p5"])
        self.assertEqual(report["summary"], qor.summarize(report["rows"]))
        pairs = recovery.compare(report)
        self.assertEqual(len(pairs), 8)
        self.assertEqual(sum(b["area"] < a["area"] for a, b in pairs), 7)
        for old, new in pairs:
            case = f"{new['family']}-{new['width']}"
            for mode in ("p5", "p6"):
                sample = report["paired"][case][mode]
                self.assertGreater(sample["synthesis_ms"], 0)
                self.assertGreater(sample["peak_rss_kib"], 0)
            for a, b in zip(old["searches"], new["searches"], strict=True):
                self.assertEqual(a["timing"], b["timing"])
                self.assertEqual(a["k"], b["k"])
                if a["recovery"] < 128:
                    self.assertEqual(a, b)
                else:
                    self.assertTrue(128 <= b["recovery"] <= 191)

    def test_reject_regressions_and_unverified_results(self):
        report = recovery.archive("group-recovery-reference.json")
        for key, value in (("area", 1e9), ("proof", "unknown"), ("delay_ns", 1.01),
                           ("native_ns", 1.01), ("rtl", "different")):
            changed = copy.deepcopy(report)
            row = next(r for r in changed["rows"] if r["flow"] == "auto")
            row[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                recovery.compare(changed)
