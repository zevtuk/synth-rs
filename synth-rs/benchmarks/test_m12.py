"""Offline checks on the M12 handoff, including corrupted evidence."""

import copy
import json
import unittest

import audit_m12 as audit


class HandoffTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.report = json.loads((audit.ROOT / "m129.json").read_bytes())

    def test_coverage_and_regression(self):
        self.assertEqual(audit.check_native(self.report), (9, 7, 99, 519456))
        self.assertEqual(audit.check_regression(self.report), 96)

    def test_rejects_incomplete_checks(self):
        for fault in ("missing", "mapping", "rtl", "mapped", "window", "proof", "timeout"):
            report = copy.deepcopy(self.report)
            row = report["cases"]["cc_edge_propagator_tx"]
            if fault == "missing":
                del report["cases"]["picorv32"]
            elif fault == "mapping":
                row["mapped_verilog"] = ""
            elif fault in ("rtl", "mapped"):
                row["simulation"]["calls"][1 if fault == "rtl" else 3]["stdout"] = "PASS 1\n"
            elif fault == "window":
                command = row["formal"]["command"]
                command[-1] = command[-1].replace("-prove-skip 1", "-prove-skip 10")
            elif fault == "proof":
                row["formal"]["stdout"] = "SUCCESS!"
            else:
                row["formal"]["exit_code"] = None
            with self.subTest(fault=fault), self.assertRaises(ValueError):
                audit.check_native(report)
