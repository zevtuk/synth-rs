"""Fast checks for both release frontend builds."""
import gzip
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from report import report
from spans import Span, analyze, parse

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks"))
import profiling


class TraceTests(unittest.TestCase):
    def test_fork_join(self):
        spans = [
            Span(1, 0, "a", 0, 120, "script", 1),
            Span(2, 1, "a", 10, 100, "batch", 2),
            Span(3, 2, "b", 15, 65, "worker", 0),
            Span(4, 2, "c", 20, 90, "worker", 0),
            Span(5, 4, "c", 21, 81, "proof", 0, 10, 8, 2),
            Span(6, 2, "a", 25, 65, "join", 0),
            Span(7, 2, "a", 65, 95, "join", 0),
        ]
        r = analyze(spans, 127)
        self.assertEqual(r["outside_ns"], 7)
        self.assertEqual(r["critical_ns"], dict(script=30, dispatch=10, worker=10, proof=60, resume=10))
        self.assertEqual(r["work_ns"]["worker"], 60)
        self.assertEqual(r["batches"][0]["join_ns"], 70)
        self.assertEqual(r["counters"]["uncached"], 2)
        self.assertEqual(sum(r["tasks"][i]["ns"] for i in r["critical_chain"]), 120)

    def test_invalid(self):
        root = Span(1, 0, "a", 0, 10, "script", 0)
        for child in [root, Span(3, 2, "a", 0, 1, "x", 0),
                      Span(2, 1, "a", 0, 11, "x", 0), Span(2, 1, "a", 0, 1, "x", 0, 1, 2)]:
            with self.assertRaises(ValueError):
                analyze([root, child], 20)
        with self.assertRaises(ValueError):
            parse("R66_V2 1 0 a 1 4 script 0 0 0 0 0 0 0")

    def test_archive(self):
        here = Path(__file__).resolve().parent
        with gzip.open(here / "samples.json.gz") as stream:
            data = json.load(stream)
        self.assertEqual(set(data["cases"]),
                         {"add-32", "alu-32", "add-128", "alu-128", "core", "default", "icache"})
        self.assertGreaterEqual(data["host"]["repeats"], 5)
        for name, case in data["cases"].items():
            q = case["qualification"]
            self.assertEqual(set(case["inputs"]["scripts"]), {"1", "3"} if "-" in name else {"1"})
            self.assertGreater(q["total_ns"], sum(q["stages_ns"].values()))
            self.assertGreater(q["stages_ns"]["simulation"], 0)
            if "-" in name:
                self.assertEqual(q["proof"], "equivalent")
            elif name != "core":
                self.assertEqual(q["sta"]["configuration"], name)
        with tempfile.TemporaryDirectory() as tmp:
            report(data, Path(tmp))
            self.assertEqual((Path(tmp) / "reference.json").read_bytes(),
                             (here / "reference.json").read_bytes())

    def test_release_cli(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "demo.sv").write_text(
                "module demo(input [7:0] a, input [7:0] b, output logic [7:0] y);"
                "assign y=a+b; endmodule\n")
            lib = ROOT / "examples/techlib/educational.lib"
            flow = (f"read_liberty {lib}; read_verilog demo.sv; "
                    "synth_auto -adder auto -jobs 3; equiv; write_verilog mapped.v")

            def run(cmd, *flags):
                return subprocess.run([ROOT / "target/release/synth-rs", *flags, "-p", cmd],
                                      cwd=tmp, text=True, capture_output=True)

            plain = run(flow)
            self.assertEqual(plain.returncode, 0, plain.stderr)
            self.assertIn("active mapped proof Equivalent (UNSAT)", plain.stdout)
            self.assertEqual(plain.stderr, "")
            mapped = folder / "mapped.v"
            expected = mapped.read_bytes()
            for jobs in (1, 3):
                mapped.unlink()
                result = run(flow.replace("jobs 3", f"jobs {jobs}"), "--trace")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, plain.stdout)
                self.assertEqual(mapped.read_bytes(), expected)
                trace = parse(result.stderr)
                report = analyze(trace, trace[0].end)
                self.assertEqual(bool(report["batches"]), jobs == 3)
                self.assertGreater(report["counters"]["queries"], 0)
            legacy = run(flow, "--profile")
            self.assertEqual(legacy.stdout, plain.stdout)
            self.assertEqual(len(profiling.parse(legacy.stderr, flow)), 5)
            error = run("bad_command")
            traced = run("bad_command", "--trace")
            self.assertEqual(error.returncode, 1)
            self.assertEqual(traced.returncode, 1)
            self.assertEqual([s for s in traced.stderr.splitlines() if not s.startswith("R66_V1 ")],
                             error.stderr.splitlines())


if __name__ == "__main__":
    unittest.main()
