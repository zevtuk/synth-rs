"""Offline checks of the full-analysis comparison."""
import json
from pathlib import Path
import unittest

import incremental
import qor


def archive(name):
    return json.loads(Path(__file__).with_name(name).read_text())


class IncrementalTests(unittest.TestCase):
    def test_matches_verified_p2_netlists(self):
        report = archive("incremental-reference.json")
        self.assertEqual(report["liberty"], qor.LIB_HASH)
        carry = archive("carry-reference.json")
        self.assertEqual(report["baseline"], carry["cli"])
        refs = {f"{r['family']}-{r['width']}": r["mapped"] for r in carry["rows"]
                if r["flow"] == "hybrid" and r["status"] == "ok"}
        rows = report["rows"]
        self.assertCountEqual([r["case"] for r in rows], list(refs))
        for row in rows:
            self.assertEqual(row["audit"]["mapped"], refs[row["case"]])
            for mode in ("baseline", "incremental"):
                self.assertEqual(len(row[mode]), 2)
                for trial in row[mode]:
                    self.assertGreater(trial["techmap_ns"], 0)
                    self.assertGreater(trial["commands_ns"], trial["techmap_ns"])
        self.assertEqual(incremental.summarize(rows), report["summary"])

    def test_reject_changed_results_and_incomplete_audit(self):
        for key in ("mapped", "unavailable", "trials", "changes", "avoided"):
            rows = archive("incremental-reference.json")["rows"]
            rows[0]["audit"][key] = -1
            with self.assertRaises(ValueError):
                incremental.summarize(rows)
