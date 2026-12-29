"""Check the P12 suite and the independent register-liveness controls."""
import hashlib
import json
from pathlib import Path
import unittest

import corpus
import real
import run
import state


class StateTests(unittest.TestCase):
    def setUp(self):
        self.manifest, self.files = corpus.load()
        self.after = json.loads(Path(__file__).with_name("state-reference.json").read_text())

    def test_paired_suite(self):
        before = json.loads(Path(__file__).with_name("predecode-reference.json").read_text())
        self.assertTrue(self.after["prune_state"])
        self.assertEqual(self.after["manifest"], run.digest(corpus.MANIFEST))
        for key in ("manifest", "liberty", "educational", "models", "yosys", "sta", "iverilog"):
            self.assertEqual(before[key], self.after[key])
        self.assertEqual(real.summarize(self.after["rows"], self.manifest), self.after["summary"])
        savings = {}
        for old, new in zip(before["rows"], self.after["rows"], strict=True):
            for key in ("family", "width", "flow", "rtl", "bench", "reset_contract", "status", "proof", "vectors"):
                self.assertEqual(old.get(key), new.get(key))
            if new.get("removed_registers"):
                self.assertEqual(new["flow"], "native")
                self.assertEqual(new["status"], "ok")
                self.assertLess(new["area"], old["area"])
                removed = old["histogram"]["DFF"] - new["histogram"]["DFF"]
                self.assertEqual(removed, new["removed_registers"])
                savings[new["family"]] = removed
            else:
                for key in ("mapped", "area", "delay_ns"):
                    self.assertEqual(old.get(key), new.get(key))
        self.assertEqual(savings, {"arbiter": 4, "uart_baud": 2})

    def test_parameter_controls(self):
        cases = {c["top"]: c for c in self.manifest["cases"]}
        rows = self.after["controls"]
        controls = {(r["top"], r["value"], r["prune"]): r for r in rows}
        self.assertEqual(len(rows), 8)
        for top, value, registers, expected, depth in [
                ("arbiter", 0, 11, 7, 12), ("arbiter", 1, 11, 11, 12),
                ("uart_baud", 25770, 54, 52, 10), ("uart_baud", 25771, 54, 54, 10)]:
            case = cases[top]
            source = b"\n".join(self.files[case["project"]+"/"+p] for p in case["sources"])
            rtl = source + b"\n" + state.WRAPPERS[top].replace("VALUE", str(value)).encode()
            old, new = (controls[top, value, enabled] for enabled in (False, True))
            for row in (old, new):
                self.assertEqual(row["rtl"], hashlib.sha256(rtl).hexdigest())
                self.assertEqual((row["proof"], row["depth"]), ("bounded", depth))
                self.assertRegex(row["mapped"], r"^[a-f0-9]{64}$")
            self.assertEqual((old["registers"], new["registers"]), (registers, expected))
            if registers == expected:
                self.assertEqual(old["mapped"], new["mapped"])
            else:
                self.assertLess(new["area"], old["area"])
