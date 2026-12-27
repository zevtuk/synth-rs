"""Reject startup evidence with missing proofs, weakened assumptions or outputs."""
import json
import unittest

import audit_m14
import m14


class Evidence(unittest.TestCase):
    def setUp(self):
        self.report = json.loads((m14.ROOT / "native.json").read_bytes())
        self.rows = self.report["cases"]

    def test_totals(self):
        self.assertEqual(audit_m14.check_native(self.report), (14, 12, 154, 553295))

    def test_omitted_reset_contract(self):
        native = self.rows["uart_tx"]["native"]
        native["command"][-1] = native["command"][-1].replace(" -assume-reset rst high", "")
        with self.assertRaisesRegex(ValueError, "startup command"):
            audit_m14.check_native(self.report)

    def test_missing_induction(self):
        native = self.rows["arbiter"]["native"]
        native["stderr"] = native["stderr"].replace("M10_SAT 4 4 UNSAT", "M10_SAT 4 4 SAT")
        with self.assertRaisesRegex(ValueError, "startup proofs"):
            audit_m14.check_native(self.report)

    def test_failed_control_proof(self):
        native = self.rows["uart_tx"]["native"]
        native["stderr"] = native["stderr"].replace("M10_SAT 4 2 UNSAT", "M10_SAT 4 2 SAT")
        with self.assertRaisesRegex(ValueError, "synchronous controls"):
            audit_m14.check_native(self.report)

    def test_unsafe_output_published(self):
        self.rows["axis_register"]["mapped_verilog"] = "invalid"
        with self.assertRaisesRegex(ValueError, "axis_register rejection"):
            audit_m14.check_native(self.report)

    def test_weaker_comparison_window(self):
        cmd = self.rows["uart_tx"]["formal"]["command"]
        cmd[-1] = cmd[-1].replace("-prove-skip 1", "-prove-skip 2")
        with self.assertRaisesRegex(ValueError, "reset window"):
            audit_m14.check_native(self.report)
