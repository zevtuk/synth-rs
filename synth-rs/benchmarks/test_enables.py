"""Compare the paired P12 and P13 external validation runs."""
import json
from pathlib import Path
import unittest

import corpus
import real
import run


class EnableTests(unittest.TestCase):
    def test_paired_suite(self):
        manifest, _ = corpus.load()
        before, after = [json.loads(Path(__file__).with_name(name+"-reference.json").read_text())
                         for name in ("state", "enables")]
        self.assertTrue(after["infer_enables"])
        self.assertEqual(after["manifest"], run.digest(corpus.MANIFEST))
        for key in ("manifest", "liberty", "educational", "models", "yosys", "sta", "iverilog", "prune_state"):
            self.assertEqual(before[key], after[key])
        self.assertEqual(real.summarize(after["rows"], manifest), after["summary"])
        self.assertEqual(len(after["rows"]), 54)
        changed = []
        for old, new in zip(before["rows"], after["rows"], strict=True):
            for key in ("family", "width", "flow", "rtl", "bench", "reset_contract", "status",
                        "proof", "vectors", "removed_registers", "delay_ns"):
                self.assertEqual(old.get(key), new.get(key))
            self.assertFalse(new.get("unavailable"))
            if new.get("enable_mode", "baseline") == "baseline":
                for key in ("mapped", "area", "histogram"):
                    self.assertEqual(old.get(key), new.get(key))
                continue
            self.assertEqual((new["flow"], new["status"], new["proof"]), ("native", "ok", "bounded"))
            self.assertEqual(old["area"], new["baseline_area"])
            self.assertLess(new["area"], old["area"])
            candidates = new["enable_candidates"]
            winner = min(candidates, key=lambda c: c["area"])
            self.assertEqual((winner["area"], winner["mode"]), (new["area"], new["enable_mode"]))
            self.assertEqual(new["histogram"]["DFFE"], old["histogram"]["DFF"])
            changed.append((new["family"], [(c["mode"], c["extracted"], c["area"]) for c in candidates]))
        self.assertEqual(changed, [("uart_tx", [("direct", 9, 463.25), ("guarded", 35, 457.25)])])
