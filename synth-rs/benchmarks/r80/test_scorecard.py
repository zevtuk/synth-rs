"""Offline release gates, including negative controls."""
import unittest

import scorecard as card


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.data = card.read(card.HERE/"evidence.json.gz")
        self.cpu = self.data["cpu"]

    def test_missing_workload(self):
        del self.data["external"]["cc_popcount"]
        with self.assertRaises(ValueError):
            card.external_rows(self.data["external"])

    def test_unknown_and_alternate_oracle(self):
        rows = card.external_rows(self.data["external"])
        self.assertEqual(rows["prim_max_tree"]["slang"], "blocked · Bitblast proof budget")
        self.assertEqual(rows["lhs_concat_dynamic"]["native"], "limited · Yosys oracle")
        self.assertEqual(rows["cc_popcount"]["slang"], "qualified")

    def test_parallel_drift(self):
        self.cpu["cases"]["default"]["samples"][1]["hashes"]["stdout"] = "0"*64
        with self.assertRaisesRegex(ValueError, "proof"):
            card.cpu_rows(self.cpu)

    def test_lost_simulation(self):
        self.cpu["cases"]["icache"]["simulation"] = []
        with self.assertRaisesRegex(ValueError, "missing simulation"):
            card.cpu_rows(self.cpu)

    def test_wrong_timing_input(self):
        self.cpu["cases"]["default"]["timing"]["netlist_sha256"] = "0"*64
        with self.assertRaisesRegex(ValueError, "timing"):
            card.cpu_rows(self.cpu)

    def test_wrong_gpu_build(self):
        self.cpu["environment"]["cli"] = "0"*64
        with self.assertRaisesRegex(ValueError, "GPU input"):
            card.gpu_rows(self.cpu, card.HERE/"samples.json.gz")

    def test_evidence_changed(self):
        self.data["pins"].pop("r79/observations.json.gz")
        with self.assertRaisesRegex(ValueError, "dependency"):
            card.render(self.data, None)


if __name__ == "__main__":
    unittest.main()
