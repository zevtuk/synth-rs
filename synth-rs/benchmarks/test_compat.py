"""Reconstruct the M12.3–8 evidence without a compiler or network."""

from collections import Counter
import hashlib
import json
import subprocess
import unittest
from unittest.mock import patch

import compat
import corpus
import gaps
import run


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


class CompatibilityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        manifest, cls.files = corpus.load()
        cls.cases = {case["top"]: case for case in manifest["cases"]}
        cls.report = json.loads((compat.EVIDENCE / "native.json").read_bytes())
        cls.study = json.loads((compat.EVIDENCE / "gaps.json").read_bytes())

    def test_native_contract(self):
        report = self.report
        self.assertEqual(report["manifest_sha256"], run.digest(corpus.MANIFEST))
        self.assertEqual(report["compiler_changes"], "")
        self.assertEqual(report["cases"].keys(), self.cases.keys())
        for key, file in (("library", "educational.lib"), ("models", "educational.v")):
            self.assertEqual(report[key + "_sha256"], run.digest(run.ROOT / "examples/techlib" / file))
        for top, case in self.cases.items():
            row = report["cases"][top]
            self.assertEqual(row["inputs"], {
                s: hashlib.sha256(self.files[case["project"] + "/" + s]).hexdigest()
                for s in case["sources"]})
            result = compat.classify(case, row["native"], "mapped_verilog" in row)
            self.assertEqual(result, {k: row[k] for k in result})
            if top not in compat.CONTROLS:
                self.assertEqual(row["native"]["exit_code"], 1)
                self.assertNotIn("simulation", row)
                if top == "arbiter":
                    self.assertEqual(row["last_completed"], "read_verilog rtl/priority_encoder.v")
                    self.assertEqual(row["first_failure"], "read_verilog rtl/arbiter.v")
                else:
                    self.assertEqual(row["diagnostic"]["code"], "E_UNSUPPORTED")
                    self.assertIn(row["diagnostic"]["location"]["path"], case["sources"])
                    self.assertEqual(row["first_failure"], "synth -top " + top)
                continue
            self.assertEqual(row["metrics"]["proofs"], 11)
            self.assertEqual(row["mapped_sha256"], digest(row["mapped_verilog"]))
            bench, count = compat.CONTROLS[top]
            sim = row["simulation"]
            self.assertEqual(sim["sha256"], digest((corpus.DIRECTORY / bench).read_text()
                                                 .replace("DUT_MODULE", top)))
            self.assertTrue(sim["passed"])
            self.assertEqual([r["exit_code"] for r in sim["calls"]], [0] * 4)
            for offset, sources in [(0, case["sources"]), (2, ["mapped.v", "../educational.v"])]:
                self.assertEqual(sim["calls"][offset]["command"][-len(sources)-1:], [*sources, bench])
                self.assertEqual(sim["calls"][offset+1]["stdout"], f"PASS {count}\n")

    def check_probe(self, row, top, texts):
        sources = {f"part{i}.sv": text for i, text in enumerate(texts)}
        self.assertEqual(row["inputs"], {p: digest(s) for p, s in sources.items()})
        self.assertEqual(row["reference"]["exit_code"], 0)
        self.assertEqual(row["reference"]["command"][-len(sources)-1:], [top, *sources])
        compiler = row["compiler"]
        script = "".join(f"read_verilog {p}; " for p in sources) + "synth -top " + top
        self.assertEqual(compiler["command"][1:], ["-p", script])
        error = compat.diagnostic(compiler["stderr"])
        self.assertEqual(compiler["exit_code"], int(error is not None))
        self.assertEqual(row["blocker"], gaps.blocker(error, sources))
        if not error:
            self.assertIn(f"validated word netlist for '{top}'", compiler["stdout"])

    def test_reductions_and_diagnostic_edits(self):
        self.assertEqual(self.study["native_sha256"], run.digest(compat.EVIDENCE / "native.json"))
        self.assertEqual(self.study["reductions"].keys(), gaps.REDUCTIONS.keys())
        for name, texts in gaps.REDUCTIONS.items():
            row = self.study["reductions"][name]
            self.check_probe(row, "dut", texts)
            self.assertEqual(row["blocker"], name)
        counts = Counter()
        self.assertEqual(self.study["cases"].keys(), self.cases.keys() - compat.CONTROLS.keys())
        for top, row in self.study["cases"].items():
            case = self.cases[top]
            sources = {s: self.files[case["project"] + "/" + s].decode() for s in case["sources"]}
            error = self.report["cases"][top]["diagnostic"]
            self.assertEqual(row["first"], gaps.blocker(error, sources))
            self.assertIn(row["first"], gaps.REDUCTIONS)
            counts[row["first"]] += 1
            variants = dict(gaps.variants(case, sources))
            self.assertEqual(list(row["variants"]), list(variants))
            for name, text in variants.items():
                self.check_probe(row["variants"][name], top, [text])
        self.assertEqual(counts, self.study["first_counts"])
        self.assertEqual(sum(counts.values()), 14)

    def test_frontend_progress(self):
        controls = set(compat.CONTROLS)
        hashes = {}
        stages = {
            "m125": controls,
            "m126": controls | {"lfsr", "uart_baud", "display_480p"},
            "m127": compat.MAPPINGS - {"bitmap_addr"},
            "m128": compat.MAPPINGS,
        }
        for step, mapped in stages.items():
            report = json.loads((compat.EVIDENCE / (step + ".json")).read_bytes())
            self.assertEqual(report["manifest_sha256"], self.report["manifest_sha256"])
            rows = report["cases"]
            self.assertEqual(rows.keys(), self.cases.keys())
            self.assertEqual({t for t, r in rows.items() if r["status"] == "mapped"}, mapped)
            self.assertEqual(rows["arbiter"]["last_completed"], "read_verilog rtl/arbiter.v")
            for top, row in rows.items():
                baseline = self.report["cases"][top]
                self.assertEqual(row["inputs"], baseline["inputs"])
                measured = compat.classify(self.cases[top], row["native"], "mapped_verilog" in row)
                self.assertEqual(measured, {k: row[k] for k in measured})
                if top in mapped:
                    self.assertEqual(row["metrics"]["proofs"], 11)
                    self.assertEqual(row["mapped_sha256"], digest(row["mapped_verilog"]))
                    self.assertEqual(row["mapped_sha256"], hashes.setdefault(top, row["mapped_sha256"]))
                if top in controls:
                    self.assertEqual(row["mapped_sha256"], baseline["mapped_sha256"])
                    self.assertTrue(row["simulation"]["passed"])
            if step == "m125":
                self.assertEqual(Counter(r["status"] for r in rows.values()),
                                 dict(mapped=3, syntax=4, unsupported=10))
            if step in ("m126", "m127"):
                limit = rows["bitmap_addr"]
                self.assertEqual((limit["first_failure"], limit["status"]), ("bitblast", "limit"))
                self.assertIn("max_learned_literals exhausted", limit["diagnostic"]["message"])
                self.assertNotIn("mapped_verilog", limit)
        self.assertEqual(Counter(r["status"] for r in rows.values()), dict(mapped=9, unsupported=8))

    def test_multiplier_search_keeps_the_query_size_and_limits(self):
        for step, verdict, literals in [("m127", "E_LIMIT", "3999931"), ("m128", "UNSAT", "14063")]:
            report = json.loads((compat.EVIDENCE / (step + ".json")).read_bytes())
            row = report["cases"]["bitmap_addr"]
            lines = row["native"]["stderr"].splitlines()
            query, = [line.split() for line in lines if line.startswith("M10_SAT 4 ")]
            self.assertEqual(query[3], verdict)
            self.assertEqual(query[5:7], ["8871", "28438"])
            self.assertEqual(query[-5], literals)
            self.assertEqual(query[-3:], ["1000000", "100000", "4000000"])

    def test_mapping_gaps(self):
        study = json.loads((compat.EVIDENCE / "m128-gaps.json").read_bytes())
        native = compat.EVIDENCE / "m128.json"
        self.assertEqual(study["native_sha256"], run.digest(native))
        rows = json.loads(native.read_bytes())["cases"]
        self.assertEqual(study["cases"].keys(), rows.keys() - compat.MAPPINGS)
        self.assertEqual(study["first_counts"], dict(power=3, division=2, initializer=1, ifdef=1, error_task=1))
        for name, texts in gaps.REDUCTIONS.items():
            row = study["reductions"][name]
            self.check_probe(row, "dut", texts)
            self.assertEqual(row["blocker"], name if name in study["first_counts"] else None)
        for top, row in study["cases"].items():
            case = self.cases[top]
            sources = {s: self.files[case["project"] + "/" + s].decode() for s in case["sources"]}
            self.assertEqual(row["first"], gaps.blocker(rows[top]["diagnostic"], sources))
            for name, text in gaps.variants(case, sources):
                self.check_probe(row["variants"][name], top, [text])

    def test_remaining_gaps(self):
        study = json.loads((compat.EVIDENCE / "m126-gaps.json").read_bytes())
        self.assertEqual(study["native_sha256"], run.digest(compat.EVIDENCE / "m126.json"))
        passed = {"default_nettype", "resetall", "multiple_sources", "wire_logic", "replication"}
        for name, texts in gaps.REDUCTIONS.items():
            row = study["reductions"][name]
            self.check_probe(row, "dut", texts)
            self.assertEqual(row["blocker"], None if name in passed else name)
        self.assertEqual(study["first_counts"], dict(clog2=5, always=2, division=2, ifdef=1, bitblast=1))
        self.assertEqual(study["cases"]["bitmap_addr"], dict(first="bitblast", variants={}))
        for top, row in study["cases"].items():
            if row["first"] == "bitblast":
                continue
            case = self.cases[top]
            sources = {s: self.files[case["project"] + "/" + s].decode() for s in case["sources"]}
            for name, text in gaps.variants(case, sources):
                self.check_probe(row["variants"][name], top, [text])

    def test_rejects_false_success_and_broken_proof(self):
        top = "cc_stream_filter"
        result = self.report["cases"][top]["native"]
        with self.assertRaises(ValueError):
            compat.classify(self.cases[top], result, False)
        for field, before, after in [("stderr", "UNSAT", "SAT"),
                                      ("stdout", "proof Equivalent", "proof Unknown"),
                                      ("stderr", "1000000 100000 4000000", "1000000 100000 5000000")]:
            broken = result | {field: result[field].replace(before, after, 1)}
            with self.assertRaises(ValueError):
                compat.classify(self.cases[top], broken, True)
        failed = self.report["cases"]["lfsr"]["native"]
        with self.assertRaises(ValueError):
            compat.classify(self.cases["lfsr"], failed, True)

    def test_timeout_and_launch_error_are_distinct(self):
        case = self.cases["lfsr"]
        cmd = ["synth-rs", "--profile", "-p", compat.flow(case)]
        for error, expected in [(subprocess.TimeoutExpired(cmd, 60), "timeout"),
                                (FileNotFoundError(), "tool_error")]:
            with patch.object(subprocess, "run", side_effect=error):
                result = compat.invoke(".", cmd)
            self.assertEqual(compat.classify(case, result, False)["status"], expected)
