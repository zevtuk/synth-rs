"""No CUDA requirements for the trace, reconstruction or archive checks."""
import gzip
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
import unittest

from report import batches, summarize
from workload import exhaustive, project, workload

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE.parent / "r66"))
from spans import parse, analyze


class Probe(unittest.TestCase):
    def test_trace(self):
        proc = subprocess.run([ROOT/"target/release/synth-rs", "--trace", "-p",
                               "read_verilog examples/and_gate.sv; synth; bitblast; aig; cuts 2"],
                              cwd=ROOT, text=True, capture_output=True, check=True)
        self.assertIn("AND roots 1 size1 1 size2 1", proc.stdout)
        spans = parse(proc.stderr)
        analyze(spans, spans[0].end)
        self.assertEqual([s.size for s in spans if s.name == "aig.cuts"], [4])

    def test_reconvergence(self):
        source = b"  assign _a3 = a & ~b;\n  assign _a4 = a & ~_a3;\n"
        sample = dict(hashes={"core_aig.sv": sha256(source).hexdigest()}, nodes=5)
        jobs, graph = workload(source, sample)
        self.assertEqual((graph["ands"], graph["levels"], graph["merges"]), (2, 2, 3))
        # The second AND has a direct separator and one through the first AND.
        self.assertEqual([project(l, f) & project(r, g) for l, r, f, g in
                          zip(*[iter(jobs)]*4, strict=True)], [2, 4, 8])
        with self.assertRaises(ValueError):
            workload(source + b" ", sample)

    def test_all_operands(self):
        rows = set(zip(*[iter(exhaustive())]*4, strict=True))
        self.assertEqual(len(rows), 1296)
        for a, b, f, g in rows:
            def bit(t, flag, row):
                pos = flag & 3
                i = (row >> (pos-1)) & 1 if pos else row
                return ((t >> i) & 1) ^ (flag >> 2)
            expected = sum((bit(a, f, i) & bit(b, g, i)) << i for i in range(4))
            self.assertEqual(project(a, f) & project(b, g), expected)

    def test_archive(self):
        with gzip.open(HERE/"samples.json.gz") as stream:
            data = json.load(stream)
        self.assertEqual(json.dumps(summarize(data), indent=2)+"\n",
                         (HERE/"reference.json").read_text())
        for name, sample in data["cases"].items():
            with self.assertRaises(ValueError):
                batches(data[name][1:], sample["merges"])


if __name__ == "__main__":
    unittest.main()
