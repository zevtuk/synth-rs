import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import compare


class ComparisonTests(unittest.TestCase):
    def test_only_input_width_changes(self):
        _, files = compare.corpus.load()
        src = files["pulp/src/cc_popcount.sv"].decode()
        self.assertEqual(compare.specialize(src, 256), src)
        for width in compare.WIDTHS:
            self.assertIn(f"InputWidth    = {width},", compare.specialize(src, width))
        for invalid in ("", src + src):
            with self.assertRaises(ValueError):
                compare.specialize(invalid, 32)

    def test_incomplete_and_wrong_proofs_rejected(self):
        shape = "i/o =   32/    1  lat =    0  and =      0"
        proof = shape + "\nUNSATISFIABLE  Time = 0.01 sec\n"
        compare.check_proof(proof, 32)
        for log in ("Error: Collapsing has failed.", shape, proof.replace("UNSAT", "SAT"),
                    proof.replace("32/", "31/"), proof.replace("lat =    0", "lat =    1")):
            with self.assertRaises(ValueError):
                compare.check_proof(log, 32)

    def test_cec_requires_positive_confirmation(self):
        compare.check_proof("Networks are equivalent.  Time = 0.01 sec", 32, compare.CEC)
        for log in ("Networks are UNDECIDED.", "Networks are NOT EQUIVALENT.", ""):
            with self.assertRaises(ValueError):
                compare.check_proof(log, 32, compare.CEC)

    def test_measurements_require_complete_combinational_design(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            log = folder / "measure.log"
            log.write_text("Longest topological path in cc_popcount (length=14):\n")
            stats = dict(num_cells_by_type={"XOR2": 2, "XNOR2": 3}, num_cells=5,
                         num_port_bits=38, sequential_area=0, area=10)
            for change in ({}, {"num_cells": 6}, {"sequential_area": 2}, {"area": 0},
                           {"num_port_bits": 37}):
                (folder / "stats.json").write_text(json.dumps(
                    {"modules": {"\\cc_popcount": stats | change}}))
                if change:
                    with self.assertRaises(ValueError):
                        compare.measurements(folder, 32)
                else:
                    self.assertEqual(compare.measurements(folder, 32)["xor_xnor"], 5)


if __name__ == "__main__":
    unittest.main()
