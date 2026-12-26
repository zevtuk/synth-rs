"""Check the frozen M11 conflict and branching measurements."""

import csv
import unittest

import tag_search


class SearchTests(unittest.TestCase):
    def setUp(self):
        with (tag_search.EVIDENCE / "search.csv").open(newline="") as f:
            header, *self.rows = csv.reader(f)
        self.assertEqual(header, tag_search.HEADER)

    def test_archived_measurements(self):
        tag_search.validate(self.rows)
        results = {(int(r[0]), r[1]): r for r in self.rows}
        for w in (4, 8, 16, 64):
            full = results[w, "Full"]
            self.assertEqual(full[2:], results[w, "OneSplit"][2:])
            record = dict(zip(tag_search.HEADER, full, strict=True))
            self.assertEqual(record["fallback"], "0")
            self.assertEqual(record["longer_visits"], "0")
            self.assertEqual(record["widest"], "3")

    def test_missing_duplicate_and_counter_drift(self):
        for rows in [self.rows[1:], self.rows + self.rows[:1]]:
            with self.assertRaises(ValueError):
                tag_search.validate(rows)
        for policy, key in [("Full", "outcome"), ("Structural", "watch_visits"),
                            ("Positive", "optional"), ("Compact", "width_1")]:
            row = next(r for r in self.rows if r[1] == policy)
            i = tag_search.HEADER.index(key)
            previous, row[i] = row[i], "99999"
            with self.assertRaises(ValueError):
                tag_search.validate(self.rows)
            row[i] = previous

    def test_learning_controls(self):
        with (tag_search.EVIDENCE / "learning.csv").open(newline="") as f:
            rows = list(csv.DictReader(f))
        results = {(r["width"], r["policy"], r["engine"]): r for r in rows}
        self.assertEqual(len(rows), 36)
        for fields in self.rows:
            old = dict(zip(tag_search.HEADER, fields, strict=True))
            w, p = fields[:2]
            if p not in ("Structural", "Full", "OneSplit"):
                continue
            cached = results[w, p, "Cached"]
            original = results[w, p, "Uncached"]
            minimized = results[w, p, "Minimized"]
            for k in old.keys() & cached.keys():
                self.assertEqual(old[k], cached[k])
            for k in cached.keys() - {"engine", "propagation_us"}:
                self.assertEqual(original[k], cached[k])
            expected = ("max_decisions" if (w, p) == ("64", "Structural")
                        else old["outcome"])
            self.assertEqual(minimized["outcome"], expected)
            for r in (cached, original, minimized):
                self.assertLessEqual(int(r["satisfied_long"]), int(r["longer_visits"]))
                self.assertLessEqual(int(r["longer_visits"]), int(r["watch_visits"]))
                self.assertLessEqual(int(r["learned_literals"]), 4_000_000)
                self.assertLessEqual(int(r["decisions"]), 1_000_000)
                self.assertLessEqual(int(r["learned_clauses"]), 100_000)
