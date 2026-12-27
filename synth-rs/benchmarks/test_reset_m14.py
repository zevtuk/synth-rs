"""Offline checks for the M14 baseline and paired-state proof transcripts."""
import json
from pathlib import Path
import unittest

import compat
import corpus
import reset_m14 as reset
import run


class ResetStudy(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.report = json.loads((reset.ROOT / "reset.json").read_bytes())
        cls.rows = cls.report["cases"]
        cls.manifest, _ = corpus.load()

    def test_pinned_blockers(self):
        previous = json.loads((reset.ROOT.parent / "m13/native.json").read_bytes())
        self.assertEqual(self.report["cli_sha256"], previous["cli_sha256"])
        self.assertEqual(self.report["manifest_sha256"], run.digest(corpus.MANIFEST))
        self.assertEqual(self.report["runner_sha256"], run.digest(Path(reset.__file__)))
        self.assertEqual(self.report["timeout_s"], 60)
        self.assertEqual(set(self.rows), {t for t, r in previous["cases"].items()
                                          if r["status"] == "unsupported"})
        for top, row in self.rows.items():
            old = previous["cases"][top]
            self.assertEqual(row["inputs"], old["inputs"])
            self.assertEqual(row["native"]["exit_code"], 1)
            self.assertEqual(compat.diagnostic(row["native"]["stderr"]), old["diagnostic"])

    def test_induction_and_controls(self):
        outputs = {"arbiter": {"grant", "grant_valid", "grant_encoded"},
                   "uart_tx": {"s_axis_tready", "txd", "busy"},
                   "axis_register": {"s_axis_tready", "m_axis_tdata", "m_axis_tkeep",
                                     "m_axis_tlast", "m_axis_tid", "m_axis_tdest",
                                     "m_axis_tuser", "m_axis_tvalid"}}
        self.assertEqual({t for t, row in self.rows.items() if "study" in row}, set(outputs))
        for top, names in outputs.items():
            case = next(c for c in self.manifest["cases"] if c["top"] == top)
            study = self.rows[top]["study"]
            self.assertEqual(study["setup"]["command"], reset.prepare(case))
            self.assertEqual(study["setup"]["exit_code"], 0)
            self.assertEqual({n for n, p in study["ports"].items() if p["direction"] == "output"}, names)
            self.assertEqual(study["pair"], reset.wrapper(top, study["ports"]))
            self.assertEqual(study["queries"].keys(), reset.queries(top).keys())
            for name, (assume, goal, expected) in reset.queries(top).items():
                reset.verify(study["queries"][name], reset.command(assume, goal), expected)

    def test_counterexample(self):
        query = self.rows["axis_register"]["study"]["queries"]["after_reset"]
        values = {fields[1]: int(fields[2]) for line in query["stdout"].splitlines()
                  if (fields := line.split()) and fields[0] == "2"}
        self.assertEqual(values[r"\a_m_axis_tvalid"], 0)
        self.assertEqual(values[r"\b_m_axis_tvalid"], 0)
        self.assertNotEqual(values[r"\a_m_axis_tdata"], values[r"\b_m_axis_tdata"])

    def test_constrained_start_is_rejected(self):
        query = self.rows["uart_tx"]["study"]["queries"]["base"]
        altered = query["stdout"].replace("No constraints for initial state found.", "")
        with self.assertRaises(ValueError):
            reset.verify(dict(query, stdout=altered), query["command"], True)

    def test_initializer_and_wildcard_progress(self):
        previous = json.loads((reset.ROOT.parent / "m13/native.json").read_bytes())
        for stage in ("initializers", "wildcard"):
            report = json.loads((reset.ROOT / (stage + ".json")).read_bytes())
            self.assertEqual(report["manifest_sha256"], previous["manifest_sha256"])
            self.assertEqual(report["cases"].keys(), previous["cases"].keys())
            for case in self.manifest["cases"]:
                top = case["top"]
                result = report["cases"][top]
                script = "".join(f"read_verilog {s}; " for s in case["sources"]) + "synth -top " + top
                self.assertEqual(result["command"][1:], ["-p", script])
                if top not in reset.TARGETS:
                    self.assertEqual(result["exit_code"], 0)
                    self.assertIn(f"validated word netlist for '{top}'", result["stdout"])
                    continue
                self.assertEqual(result["exit_code"], 1)
                error = compat.diagnostic(result["stderr"])
                if top not in reset.EXPOSE:
                    self.assertEqual(error, previous["cases"][top]["diagnostic"])
                elif stage == "initializers" and top != "uart_tx":
                    self.assertEqual(error["code"], "E_SYNTAX")
                    self.assertIn('found "*"', error["message"])
                else:
                    self.assertEqual(error["code"], "E_RESET")
                    self.assertIn("proven reset contract", error["message"])

    def test_wildcard_mapping_regression(self):
        import zipfile
        previous = json.loads((reset.ROOT.parent / "m13/native.json").read_bytes())
        with zipfile.ZipFile(reset.ROOT / "mapping.zip") as archive:
            word = archive.read("word.json")
            self.assertEqual(word, (reset.ROOT / "wildcard.json").read_bytes())
            self.assertEqual(archive.read("educational.lib"),
                             (run.ROOT / "examples/techlib/educational.lib").read_bytes())
            for case in self.manifest["cases"]:
                top = case["top"]
                result = json.loads(archive.read(top + "/profile.json"))
                mapped = top + "/mapped.v"
                measured = compat.classify(case, result, mapped in archive.namelist())
                if top in reset.TARGETS:
                    self.assertNotIn(mapped, archive.namelist())
                    self.assertEqual(measured["diagnostic"],
                                     compat.diagnostic(json.loads(word)["cases"][top]["stderr"]))
                else:
                    self.assertEqual(measured["metrics"]["proofs"], 11)
                    self.assertEqual(archive.read(mapped).decode(), previous["cases"][top]["mapped_verilog"])
