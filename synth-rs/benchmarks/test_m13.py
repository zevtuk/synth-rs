"""Evidence checks must reject missing or contradictory results."""
import json
import unittest

import audit_m13


class Evidence(unittest.TestCase):
    def setUp(self):
        self.report = json.loads((audit_m13.ROOT / "native.json").read_bytes())
        self.rows = self.report["cases"]

    def test_totals(self):
        self.assertEqual(audit_m13.check_native(self.report), (12, 10, 132, 521281))

    def test_no_mapped_simulation(self):
        self.rows["priority_encoder"]["simulation"]["calls"].pop()
        with self.assertRaisesRegex(ValueError, "simulator exit"):
            audit_m13.check_native(self.report)

    def test_missing_unsat(self):
        abc = self.rows["cc_popcount"]["abc"]
        abc["stdout"] = abc["stdout"].replace("UNSATISFIABLE", "SATISFIABLE")
        with self.assertRaisesRegex(ValueError, "BDD proof"):
            audit_m13.check_native(self.report)

    def test_wrong_input(self):
        self.rows["cc_onehot"]["inputs"].clear()
        with self.assertRaisesRegex(ValueError, "inputs"):
            audit_m13.check_native(self.report)
