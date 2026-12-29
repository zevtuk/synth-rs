"""Regression checks against the archived pre-sharing carry run."""
import copy
import unittest

import qor
from recovery import archive
import sharing


class SharingTests(unittest.TestCase):
    def test_shared_mappings_and_original_candidates(self):
        report = archive("sharing-reference.json")
        self.assertEqual(report["p6"], archive("group-recovery-reference.json")["cli"])
        self.assertEqual(report["summary"], qor.summarize(report["rows"]))
        pairs = sharing.compare(report)
        self.assertCountEqual([new["width"] for old, new in pairs], qor.WIDTHS)
        for old, new in pairs:
            self.assertEqual(set(new["candidates"]), set(old["candidates"]) | {"shared"})
            self.assertTrue(new["candidates"]["shared"]["feasible"])
            self.assertAlmostEqual(new["candidates"]["shared"]["area"], new["area"], places=5)
            self.assertEqual([s["k"] for s in new["searches"]], [4, 4, 4, 3])
            self.assertLess(new["cells"], old["cells"])
            sample = report["paired"][f"alu-{new['width']}"]
            for mode in ("p6", "p7"):
                self.assertGreater(sample[mode]["synthesis_ms"], 0)
                self.assertGreater(sample[mode]["peak_rss_kib"], 0)

    def test_changed_candidates_and_unverified_rows_fail(self):
        report = archive("sharing-reference.json")
        for key, value in (("candidates", {}), ("proof", "unknown"), ("area", 1e9),
                           ("native_ns", 1.01), ("delay_ns", 1.01)):
            changed = copy.deepcopy(report)
            row = next(r for r in changed["rows"] if r["flow"] == "auto" and r["family"] == "alu")
            row[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                sharing.compare(changed)
