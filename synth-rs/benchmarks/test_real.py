"""Offline regression checks for the P9 evidence and its denominators."""
import hashlib
import json
from pathlib import Path
import unittest

import real
from real import corpus, run


class RealTests(unittest.TestCase):
    def setUp(self):
        self.manifest, self.files = corpus.load()
        self.report = json.loads(Path(__file__).with_name("real-reference.json").read_text())
        self.rows = self.report["rows"]

    def test_inputs_and_coverage(self):
        self.assertEqual(self.report["manifest"], run.digest(corpus.MANIFEST))
        self.assertEqual(self.report["liberty"], real.qor.LIB_HASH)
        self.assertEqual(self.report["educational"], run.digest(real.LIB / "educational.lib"))
        self.assertEqual(self.report["models"], run.digest(real.LIB / "educational.v"))
        self.assertEqual(len(self.rows), 54)
        summary = real.summarize(self.rows, self.manifest)
        self.assertEqual(summary, self.report["summary"])
        self.assertEqual(summary["comb"]["paired"], 15)
        self.assertEqual(summary["comb"]["met_1ns"], [15, 14])
        self.assertEqual(summary["seq"]["paired"], 8)
        for row, (case, w, flow) in zip(self.rows, real.matrix(self.manifest)):
            top = case["top"]
            if w is not None:
                source = b"\n".join(self.files[case["project"]+"/"+p] for p in case["sources"])
                rtl = source + real.wrapper(top, w)[1].encode()
                self.assertEqual(row["rtl"], hashlib.sha256(rtl).hexdigest())
            elif row["status"] == "ok":
                directory = run.ROOT / "benchmarks/generated" if top in real.m14.NEW else corpus.DIRECTORY
                text = (directory / real.BENCHES[top][0]).read_text().replace("DUT_MODULE", top)
                self.assertEqual(row["bench"], hashlib.sha256(text.encode()).hexdigest())
                self.assertEqual(sum(row["histogram"].values()), row["cells"])
            if row["status"] == "ok":
                self.assertRegex(row["mapped"], r"^[a-f0-9]{64}$")

    def test_parity_proof_coverage_and_mapping_stability(self):
        report = json.loads(Path(__file__).with_name("parity-reference.json").read_text())
        for key in ("manifest", "liberty", "educational", "models", "yosys", "sta", "iverilog"):
            self.assertEqual(report[key], self.report[key])
        summary = real.summarize(report["rows"], self.manifest)
        self.assertEqual(summary, report["summary"])
        self.assertEqual(summary["comb"]["paired"], 16)
        self.assertEqual(summary["comb"]["met_1ns"], [16, 15])
        for old, new in zip(self.rows, report["rows"], strict=True):
            for key in ("family", "width", "flow", "rtl", "bench"):
                self.assertEqual(old.get(key), new.get(key))
            if (old["family"], old["width"], old["flow"]) == ("cc_gray_to_binary", 64, "auto"):
                self.assertIn("max_learned_literals exhausted", old["reason"])
                self.assertEqual(new["status"], "ok")
                self.assertEqual(new["proof"], "equivalent")
                self.assertRegex(new["mapped"], r"^[a-f0-9]{64}$")
            else:
                for key in ("status", "mapped", "area", "delay_ns", "proof", "vectors"):
                    self.assertEqual(old.get(key), new.get(key))

    def test_predecode_changes_only_verified_encoder_banks(self):
        before = json.loads(Path(__file__).with_name("parity-reference.json").read_text())
        after = json.loads(Path(__file__).with_name("predecode-reference.json").read_text())
        for key in ("manifest", "liberty", "educational", "models", "yosys", "sta", "iverilog"):
            self.assertEqual(before[key], after[key])
        self.assertEqual(real.summarize(after["rows"], self.manifest), after["summary"])
        improved = {}
        for old, new in zip(before["rows"], after["rows"], strict=True):
            for key in ("family", "width", "flow", "rtl", "bench", "status", "proof", "vectors"):
                self.assertEqual(old.get(key), new.get(key))
            if new.get("predecode"):
                self.assertEqual((new["family"], new["flow"]), ("priority_encoder", "auto"))
                self.assertEqual(new["predecode"], [dict(trials=1, changes=1)])
                self.assertEqual(new["proof"], "equivalent")
                self.assertLess(new["area"], old["area"])
                self.assertLess(new["delay_ns"], old["delay_ns"])
                improved[new["width"]] = new
            else:
                for key in ("mapped", "area", "delay_ns"):
                    self.assertEqual(old.get(key), new.get(key))
        self.assertEqual(set(improved), {32, 64})
        failed, closed = after["tight"]
        for report, row in [(before, failed), (after, closed)]:
            self.assertEqual(row["rtl"], improved[64]["rtl"])
            self.assertEqual(row["period_ns"], 0.6)
            self.assertEqual(row["cli"], report["cli"])
        self.assertEqual(failed["status"], "synthesis_error")
        self.assertIn("E_MAP", failed["reason"])
        self.assertLess(max(failed["candidate_slack_ns"]), 0)
        self.assertEqual(closed["status"], "ok")
        self.assertEqual(closed["proof"], "equivalent")
        self.assertEqual(closed["vectors"], 195)
        self.assertLessEqual(closed["delay_ns"], closed["period_ns"])

    def test_missing_or_duplicate_flow(self):
        for rows in (self.rows[:-1], [self.rows[1], *self.rows[1:]]):
            with self.assertRaises(ValueError):
                real.summarize(rows, self.manifest)

    def test_invalid_evidence(self):
        for change in (dict(proof="bounded"), dict(vectors=1), dict(rtl="changed"),
                       dict(area=float("nan")), dict(delay_ns=0)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                real.summarize([self.rows[0] | change, *self.rows[1:]], self.manifest)
        seq = next(r for r in self.rows if r["width"] is None and r["status"] == "ok")
        seq["reset_contract"] = not seq["reset_contract"]
        with self.assertRaises(ValueError):
            real.summarize(self.rows, self.manifest)

    def test_unverified_measurements_never_count(self):
        for row in self.rows:
            if row["flow"] == "abc":
                row["status"] = "unverified"
        for group in real.summarize(self.rows, self.manifest).values():
            self.assertEqual(group["paired"], 0)
            self.assertEqual(group["metrics"], {})
            self.assertGreater(group["native_verified"], 0)
