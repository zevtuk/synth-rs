"""M11 handoff integrity and negative controls, with no compiler dependency."""

import json
import unittest

import audit_m11 as audit
import run


class HandoffTests(unittest.TestCase):
    def test_full_comparison(self):
        self.assertEqual(len(run.cases()), 9)
        self.assertEqual(len(run.cases(extended=True)), 16)
        table, pairs = audit.compare()
        self.assertEqual(table, (audit.ROOT / "comparison.csv").read_text())
        self.assertEqual(set(pairs), {"before", "final"})

    def test_missing_case_changed_mapping_and_dropped_profile(self):
        files = audit.group(audit.read_archive(audit.ROOT / "regression.tar.gz"), "profile")
        report = json.loads(files["results.json"])
        del report["cases"]["tag_match_64"]
        for change in ({"results.json": json.dumps(report)},
                       {"tag_match_16/mapped.v": b""},
                       {"arbiter_8/synth-0.log": b""}):
            with self.subTest(file=next(iter(change))), self.assertRaises(ValueError):
                audit.validate_run(files | change, True)

    def test_split_study_includes_all_observables(self):
        report = json.loads((audit.ROOT / "resolved.json").read_text())["cases"]
        expected = {(w, split) for w in (4, 8, 16, 64) for split in ("true", "false")}
        for line in (audit.ROOT / "phase.txt").read_text().splitlines():
            marker, width, split, *counts = line.split()
            self.assertEqual(marker, "M11_PHASE")
            w = int(width)
            expected.remove((w, split))
            row = report[f"tag_match_{w}"]
            queries, clauses, decisions, conflicts = map(int, counts)
            if split == "true":
                self.assertEqual(queries, 3 * w + 9)
                self.assertGreater(clauses, row["clauses"])
                self.assertGreater(conflicts, row["conflicts"])
            else:
                self.assertEqual((queries, clauses, decisions, conflicts),
                                 (1, row["clauses"], row["decisions"], row["conflicts"]))
        self.assertFalse(expected)
