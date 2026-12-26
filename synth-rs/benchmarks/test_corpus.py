"""Offline integrity tests for the external RTL and its acquisition evidence."""

import copy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import corpus


class CorpusTests(unittest.TestCase):
    def setUp(self):
        self.manifest, self.files = corpus.load()

    def test_reference_coverage_and_source_order(self):
        path = corpus.run.ROOT.parent / "docs/synth-rs/m12/reference.json"
        report = json.loads(path.read_bytes())
        self.assertEqual(report["manifest_sha256"], corpus.run.digest(corpus.MANIFEST))
        cases = self.manifest["cases"]
        self.assertEqual(len(self.manifest["projects"]), 5)
        self.assertEqual(len(cases), 17)
        self.assertEqual(self.manifest["smoke_tops"], ["cc_binary_to_gray", "cc_gray_to_binary"])
        self.assertEqual(len(self.files), 24)
        self.assertEqual(sum(c["kind"] == "comb" for c in cases), 6)
        self.assertEqual(set(report["cases"]), {c["top"] for c in cases})
        for case in cases:
            row = report["cases"][case["top"]]
            self.assertEqual(row["exit_code"], 0)
            self.assertEqual(row["command"], [
                "iverilog", "-g2012", "-gstrict-expr-width", "-tnull", "-s",
                case["top"], *case["sources"]])
        self.assertEqual(report["cases"]["arbiter"]["command"][-2:],
                         ["rtl/priority_encoder.v", "rtl/arbiter.v"])

    def test_rejects_bad_pins_members_and_tops(self):
        for change in ("branch", "notice", "escape", "source", "duplicate"):
            manifest = copy.deepcopy(self.manifest)
            project = manifest["projects"]["pulp"]
            if change == "branch":
                project["revision"] = "main"
            elif change == "notice":
                project["notices"] = []
            elif change == "escape":
                project["sha256"]["../LICENSE"] = project["sha256"].pop("LICENSE")
                project["notices"] = ["../LICENSE", "LICENSE"]
            elif change == "source":
                manifest["cases"][0]["sources"] = ["src/missing.sv"]
            else:
                manifest["cases"].append(manifest["cases"][0])
            with self.subTest(change=change), self.assertRaises(ValueError):
                corpus.inventory(manifest)

    def test_rejects_damaged_or_incomplete_bundle(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "trial.zip"
            for change in ("changed", "missing", "extra"):
                files = self.files.copy()
                if change == "changed":
                    files["axis/rtl/arbiter.v"] += b"\n"
                elif change == "missing":
                    del files["pico/COPYING"]
                else:
                    files["unexpected.sv"] = b""
                with zipfile.ZipFile(path, "w") as z:
                    for name, data in files.items():
                        z.writestr(name, data)
                with self.subTest(change=change), self.assertRaises(ValueError):
                    corpus.load(path)

    @patch.object(corpus.run, "output", return_value="reference")
    @patch.object(corpus.subprocess, "run")
    def test_reference_failure_is_recorded_and_fails_run(self, command, _version):
        command.return_value.returncode = 1
        command.return_value.stdout = b"missing dependency\n"
        with tempfile.TemporaryDirectory() as temp:
            with self.assertRaisesRegex(ValueError, "reference failure"), patch("builtins.print"):
                corpus.reference(Path(temp), self.manifest, self.files)
            rows = json.loads((Path(temp) / "reference.json").read_bytes())["cases"]
            self.assertEqual(len(rows), 17)
            self.assertEqual(rows["arbiter"]["exit_code"], 1)
            self.assertEqual(rows["arbiter"]["diagnostics"], "missing dependency\n")
