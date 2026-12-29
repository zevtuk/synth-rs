import json
from pathlib import Path
import unittest

import crossover


# Two inputs, XOR and carry outputs, with complemented fanins and root.
HALF = """aag 6 2 0 2 4
2
4
13
10
6 5 2
8 4 3
10 4 2
12 9 7
i0 data_i[0]
i1 data_i[1]
o0 popcount_o[0]
o1 popcount_o[1]
c
"""


def fingerprint(text):
    return crossover.signature(*crossover.graph(text, 2), 2)


class CrossoverTests(unittest.TestCase):
    def test_node_numbering_and_commutation(self):
        ref = fingerprint(HALF)
        self.assertEqual((ref["ands"], ref["depth"], ref["complemented"], ref["xor_patterns"]),
                         (4, 2, 5, 1))
        self.assertEqual(ref, fingerprint(HALF.replace("6 5 2\n8 4 3", "6 4 3\n8 5 2")))
        self.assertEqual(ref, crossover.signature(
            {3: (2, 5), 4: (3, 4), 5: (2, 4), 6: (7, 9)}, [13, 10], 2))

    def test_matching_counts_are_insufficient(self):
        ref = fingerprint(HALF)
        for changed in (HALF.replace("13\n10", "10\n13"), HALF.replace("12 9 7", "12 11 7"),
                        HALF.replace("13\n10", "12\n11")):
            actual = fingerprint(changed)
            for key in ("ands", "depth", "complemented"):
                self.assertEqual(ref[key], actual[key])
            self.assertNotEqual(ref["sha256"], actual["sha256"])

    def test_bad_interface_forward_references_and_duplicates(self):
        for changed in (HALF.replace("2 0 2", "2 1 2"), HALF.replace("i0 data_i[0]", "i0 data_i[1]"),
                        HALF.replace("6 5 2", "6 7 2"), HALF.replace("8 4 3", "8 5 2"),
                        HALF.replace("13\n10", "15\n10")):
            with self.assertRaises(ValueError):
                fingerprint(changed)

    def test_reference_pairs_and_deltas(self):
        report = json.loads(Path(__file__).with_name("crossover-reference.json").read_text())
        self.assertEqual([r["width"] for r in report["results"]], list(crossover.compare.WIDTHS))
        for result in report["results"]:
            rows = result["rows"]
            control = result["native_control"]
            for left, right in ("AB", "CD"):
                self.assertEqual(rows[left]["graph"], rows[right]["graph"])
                self.assertEqual(rows[left]["mapper"], "synth-rs")
                self.assertEqual(rows[right]["mapper"], "abc")
            for row in rows.values():
                self.assertEqual(row["graph"], row["imported"])
                self.assertEqual(row["source_sha256"], control["source_sha256"])
                self.assertEqual(row["source_miter"], "equivalent")
                self.assertEqual(row["checks_per_design"], 1025 + 3 * result["width"])
                self.assertEqual(row["instances"], sum(row["cells"].values()))
                self.assertFalse(row["cells"].keys() - crossover.CELLS)
            for metric in ("area", "depth", "xor_xnor"):
                values = [rows[label][metric] for label in "ABCD"]
                self.assertEqual(result["effects"][metric], crossover.effects(*values))

    def test_contrasts(self):
        self.assertEqual(crossover.effects(100, 90, 80, 75),
                         dict(mapper_on_native=10, mapper_on_yosys=5, producer_with_rust=20,
                              producer_with_abc=15, interaction=5))


if __name__ == "__main__":
    unittest.main()
