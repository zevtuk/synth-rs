"""Audit P3 results against the P2 controls without needing a toolchain."""
import json
from pathlib import Path
import unittest

import compare


class ReductionResults(unittest.TestCase):
    def test_control_and_verified_candidates(self):
        here = Path(__file__).parent
        prior = json.loads((here / "crossover-reference.json").read_text())
        study = json.loads((here / "reductions-reference.json").read_text())
        self.assertEqual(prior["library_sha256"], study["library_sha256"])
        self.assertEqual(prior["models_sha256"], study["models_sha256"])
        self.assertEqual([r["width"] for r in study["results"]], list(compare.WIDTHS))
        for p2, p3 in zip(prior["results"], study["results"], strict=True):
            self.assertEqual(p2["width"], p3["width"])
            rows = p3["rows"]
            self.assertEqual(set(rows), {"balanced", "csa31", "csa63"})
            for tool, control in (("native", p2["native_control"]), ("abc", p2["rows"]["B"])):
                self.assertEqual(rows["balanced"][tool]["mapped_sha256"], control["mapped_sha256"])
                for row in rows.values():
                    self.assertEqual(row["graph"], row["abc"]["imported"])
                    r = row[tool]
                    self.assertEqual(r["source_sha256"], control["source_sha256"])
                    self.assertEqual(r["source_miter"], "equivalent")
                    self.assertEqual(r["checks_per_design"], 1025 + 3 * p3["width"])
                    self.assertEqual(r["area_change_pct"], round(100 * (r["area"]/control["area"] - 1), 2))
                    self.assertEqual(r["depth_change"], r["depth"] - control["depth"])


if __name__ == "__main__":
    unittest.main()
