"""Check the paired P14 corpus and operator controls."""
import itertools
import json
from pathlib import Path
import unittest

import corpus
import cut_recovery
import real
import run


class CutRecoveryTests(unittest.TestCase):
    def setUp(self):
        self.old = json.loads(Path(__file__).with_name("enables-reference.json").read_text())
        self.new = json.loads(Path(__file__).with_name("cut-recovery-reference.json").read_text())

    def test_paired_suite(self):
        manifest, _ = corpus.load()
        self.assertEqual(self.new["manifest"], run.digest(corpus.MANIFEST))
        for key in ("manifest", "liberty", "educational", "models", "yosys", "sta", "iverilog",
                    "prune_state", "infer_enables"):
            self.assertEqual(self.old[key], self.new[key])
        self.assertEqual(real.summarize(self.new["rows"], manifest), self.new["summary"])
        self.assertEqual(len(self.new["rows"]), 54)
        changes = {}
        for old, new in zip(self.old["rows"], self.new["rows"], strict=True):
            for key in ("family", "width", "flow", "rtl", "bench", "reset_contract", "status",
                        "proof", "vectors", "removed_registers", "enable_mode", "sequential_area", "delay_ns"):
                self.assertEqual(old.get(key), new.get(key))
            if "recovery" not in new:
                for key in ("mapped", "area", "histogram"):
                    self.assertEqual(old.get(key), new.get(key))
                continue
            self.assertEqual((new["flow"], new["status"], new["proof"]), ("native", "ok", "bounded"))
            self.assertNotEqual(old["mapped"], new["mapped"])
            r = new["recovery"]
            self.assertEqual((old["area"], new["area"]), (r["before"], r["after"]))
            self.assertLessEqual(r["depth_after"], r["depth_before"])
            changes[new["family"]] = old["area"] - new["area"]
        self.assertEqual(changes, dict(sqrt_int=0.5, bitmap_addr=0.75, uart_baud=2,
                                       display_480p=6.75, uart_tx=3))

    def test_operator_grid(self):
        self.assertEqual(self.new["baseline_cli"], self.old["cli"])
        rows = self.new["operators"]
        self.assertEqual(len(rows), 250)
        for width, wins in [(4, 8), (8, 17)]:
            saved = []
            for ops in itertools.product(cut_recovery.OPS, repeat=3):
                before, after = rows[str(width) + "".join(ops)]
                self.assertGreater(after, 0)
                self.assertLessEqual(after, before)
                saved.append(before - after)
            self.assertEqual(sum(x > 0 for x in saved), wins)
