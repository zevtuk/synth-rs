"""Regression checks for the isolated bitblast replay."""

import hashlib
import json
import tarfile
import unittest

import tag_proof


LIMIT = """M10_PASS 3 bitblast 100 error
M10_SAT 3 1 E_LIMIT 80 10 15 10 100001 1 4 1 7 12 0 1000000 100000 4000000
M10_PROP 3 1 60 5 1 0 0 0 0 1 0 0 1 0 1 0
error: E_LIMIT: bitblast verification: SAT unknown: max_conflicts exhausted; limits
"""
BASELINE = LIMIT.replace("_SAT 3", "_SAT 4").replace("_PROP 3", "_PROP 4")


class TagReplayTests(unittest.TestCase):
    def test_limit_is_unknown_even_if_timing_changes(self):
        row = tag_proof.check(LIMIT.replace("80 10", "90 10"), BASELINE, 1, False)
        self.assertEqual(row["verdict"], "unknown (max_conflicts)")
        self.assertEqual(row["longer_visits"], 2)

    def test_rejects_publication_or_trace_drift(self):
        for text, status, emitted in [
                (LIMIT, 0, False), (LIMIT, 1, True), (LIMIT + "M10_PASS 4 stat 0 ok", 1, False),
                (LIMIT.replace("100001", "100000"), 1, False),
                (LIMIT.replace("60 5", "60 6"), 1, False),
                (LIMIT.replace("max_conflicts", "max_decisions"), 1, False),
                (LIMIT.replace("M10_SAT 3 1", "M10_SAT 3"), 1, False),
                (LIMIT.replace("M10_PROP", "missing"), 1, False),
                (LIMIT + LIMIT, 1, False)]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                tag_proof.check(text, BASELINE, status, emitted)

    def test_frozen_replay_against_original_queries(self):
        evidence = tag_proof.EVIDENCE.parent / "m11"
        baseline = tag_proof.EVIDENCE / "qualification.tar.gz"
        report = (evidence / "baseline.json").read_bytes()
        rows = json.loads(report)
        self.assertEqual(tag_proof.run.digest(baseline), rows["baseline_sha256"])
        with tarfile.open(evidence / "replay.tar.gz") as trial, tarfile.open(baseline) as original:
            self.assertEqual(trial.extractfile("./results.json").read(), report)
            for width in tag_proof.WIDTHS:
                name = f"tag_match_{width}"
                row = rows["cases"][name]
                prefix = f"./{name}/"
                previous = f"./both/{name}/"
                for file in ("input.sv", "bench.sv"):
                    self.assertEqual(trial.extractfile(prefix + file).read(),
                                     original.extractfile(previous + file).read())
                before = original.extractfile(previous + "synth-0.log").read().decode()
                log = trial.extractfile(prefix + "proof.log").read().decode()
                emitted = prefix + "bits.v" in trial.getnames()
                self.assertEqual(emitted, width in (4, 8))
                result = tag_proof.check(log, before, 0 if emitted else 1, emitted)
                for key, value in result.items():
                    self.assertEqual(value, row[key])
                rtl = trial.extractfile(prefix + "rtl.log").read()
                self.assertEqual(rtl.decode().strip(), row["rtl"])
                if emitted:
                    self.assertEqual(trial.extractfile(prefix + "bits.log").read(), rtl)
                    bits = trial.extractfile(prefix + "bits.v").read()
                    self.assertEqual(hashlib.sha256(bits).hexdigest(), row["bits_sha256"])

    def test_resolved_production_proofs_and_emissions(self):
        evidence = tag_proof.EVIDENCE.parent / "m11"
        report = (evidence / "resolved.json").read_bytes()
        rows = json.loads(report)
        baseline = tag_proof.EVIDENCE / "qualification.tar.gz"
        self.assertEqual(rows["baseline_sha256"], tag_proof.run.digest(baseline))
        self.assertEqual(rows["mapped_flow"], tag_proof.run.FLOW)
        old = json.loads((evidence / "baseline.json").read_bytes())["cases"]
        self.assertEqual(rows["cases"].keys(), old.keys())
        with tarfile.open(evidence / "resolved.tar.gz") as trial, tarfile.open(baseline) as original:
            self.assertEqual(trial.extractfile("./results.json").read(), report)
            for file in ("educational.lib", "educational.v"):
                self.assertEqual(trial.extractfile("./" + file).read(),
                                 original.extractfile("./both/" + file).read())
            for width in tag_proof.WIDTHS:
                name = f"tag_match_{width}"
                row = rows["cases"][name]
                prefix = f"./{name}/"
                previous = f"./both/{name}/"
                for file in ("input.sv", "bench.sv", "rtl.log"):
                    self.assertEqual(trial.extractfile(prefix + file).read(),
                                     original.extractfile(previous + file).read())
                before = original.extractfile(previous + "synth-0.log").read().decode()
                log = trial.extractfile(prefix + "proof.log").read().decode()
                mapped = trial.extractfile(prefix + "mapped-proof.log").read().decode()
                result = tag_proof.resolved(width, log, mapped, before)
                for key, value in result.items():
                    self.assertEqual(row[key], value)
                for stage in ("rtl", "bits", "mapped"):
                    verdict = trial.extractfile(prefix + stage + ".log").read().decode()
                    self.assertEqual(verdict, row["rtl"] + "\n")
                for stage in ("bits", "mapped"):
                    data = trial.extractfile(prefix + stage + ".v").read()
                    self.assertEqual(hashlib.sha256(data).hexdigest(), row[stage + "_sha256"])
                self.assertEqual(row["input_sha256"], old[name]["input_sha256"])
                if width <= 8:
                    self.assertEqual(row["bits_sha256"], old[name]["bits_sha256"])
                    self.assertEqual(trial.extractfile(prefix + "mapped.v").read(),
                                     original.extractfile(previous + "mapped.v").read())
                with self.assertRaises(ValueError):
                    tag_proof.resolved(width, log, mapped.replace("UNSAT", "SAT", 1), before)
