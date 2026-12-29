"""Offline checks of P8 polarity rewrites and the paired P7 reference."""
import copy
import unittest

import phase
import qor
from recovery import archive


class PhaseTests(unittest.TestCase):
    def test_verified_improvements_and_trial_counts(self):
        report = archive("phase-reference.json")
        self.assertEqual(report["p7"], archive("sharing-reference.json")["cli"])
        self.assertEqual(report["summary"], qor.summarize(report["rows"]))
        pairs = phase.compare(report)
        self.assertEqual(len(pairs), 8)
        for old, new in pairs:
            sample = report["paired"][f"{new['family']}-{new['width']}"]
            self.assertGreater(sample["changes"], 0)
            self.assertLess(new["cells"], old["cells"])
            self.assertEqual(sample["trials"],
                             new["searches"][-1]["recovery"] - old["searches"][-1]["recovery"])
            for name in ("p7", "p8"):
                self.assertGreater(sample[name]["synthesis_ms"], 0)
                self.assertGreater(sample[name]["peak_rss_kib"], 0)

    def test_reject_changed_timing_search_or_lost_proof(self):
        report = archive("phase-reference.json")
        for key, value in (("proof", "unknown"), ("area", 1e9), ("native_ns", 1.1),
                           ("delay_ns", 1.1), ("selected", "invalid")):
            changed = copy.deepcopy(report)
            row = next(r for r in changed["rows"] if r["flow"] == "auto")
            row[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                phase.compare(changed)
        for field in ("timing", "recovery"):
            changed = copy.deepcopy(report)
            row = next(r for r in changed["rows"] if r["flow"] == "auto")
            row["searches"][0][field] += 64
            with self.subTest(field=field), self.assertRaises(ValueError):
                phase.compare(changed)
