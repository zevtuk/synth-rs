"""Small release regressions for the early path advisor and its R65 join."""
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from score import compare, compare_selection, endpoint

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / "target/release/synth-rs"
FRONTEND = "slang" if "--slang" in sys.argv else "native"


def rows(text):
    return [s.split("\t") for s in text.splitlines() if s.startswith("R67_V1\t")]


class Paths(unittest.TestCase):
    def cli(self, script, work=ROOT, success=True):
        p = subprocess.run([CLI, "-p", script], cwd=work, text=True, capture_output=True)
        self.assertEqual(p.returncode, 0 if success else 1, p.stderr)
        return p.stdout if success else p.stderr

    def test_stages(self):
        start = f"read_verilog examples/timing.sv; synth -frontend {FRONTEND}"
        cmd = start + "; report_paths 1; bitblast; report_paths 1; aig; report_paths 1; equiv"
        text = self.cli(cmd)
        self.assertEqual(text, self.cli(cmd))
        self.assertIn("advisory", text)
        self.assertIn("Equivalent (UNSAT)", text)
        records = rows(text)
        self.assertEqual(len(records), 12)
        ff = [r for r in records if r[4] == "clk:Posedge"]
        self.assertEqual(len(ff), 6)
        self.assertEqual(len({r[6] for r in ff}), 1)
        self.assertEqual({r[1] for r in ff}, {"word", "bit", "aig"})
        self.assertTrue(all(r[9] == "io" and "timing.sv:2:" in r[10] for r in ff))
        self.assertEqual(len({r[11] for r in ff if r[1] != "word"}), 1)
        self.assertEqual([r[6] for r in records if r[1] == "word" and r[4] == "io"],
                         ["io:y[0]", "io:q[0]"])

    def test_operators(self):
        with TemporaryDirectory() as tmp:
            Path(tmp, "op.sv").write_text("""
module op(input logic [7:0] a,b, input logic s, output logic y, output logic fixed);
  assign y = s ? (|(a+b)) : a[0];
  assign fixed = 1'b1;
endmodule
""")
            start = f"read_verilog op.sv; synth -frontend {FRONTEND}; report_paths all"
            text = self.cli(start + "; report_paths all -depth", tmp)
            self.assertIn("R67_SKIP", text)
            weighted, depth = ([r for r in rows(text) if r[2] == m] for m in ("weighted", "depth"))
            self.assertEqual(len(weighted), 2)
            self.assertGreater(int(weighted[0][7]), int(depth[0][7]))
            self.assertGreater(int(weighted[0][7]), int(weighted[1][7]))
            for op in ("mux", "add", "reduce", "peak_loads"):
                self.assertIn(op, weighted[0][12])

    def test_storage(self):
        text = self.cli(f"read_verilog crates/cli/tests/fixtures/sram.sv; synth -frontend {FRONTEND}; "
                        "report_paths all; bitblast; report_paths all; aig; report_paths all")
        for stage in ("word", "bit", "aig"):
            self.assertTrue(any(r[1] == stage and r[6].startswith("sram:") and r[4] == "clk:Posedge"
                                for r in rows(text)))
        with TemporaryDirectory() as tmp:
            Path(tmp, "gate.sv").write_text("""
module gate(input logic clk,en,d,output logic q);
  logic e,g;
  always_latch if (!clk) e = en;
  assign g = e & clk;
  always_ff @(posedge g) q <= d;
endmodule
""")
            text = self.cli(f"read_verilog gate.sv; synth -frontend {FRONTEND}; report_paths", tmp)
            self.assertIn("latch:__synth_latch0_d[0]", text)
            self.assertIn("__synth_latch0_clk:Posedge", text)
            self.assertIn("clk:Low", text)

    def test_rejections(self):
        for suffix in ("0", "-1", "one", "1 2", "1 -depth -depth"):
            self.assertIn("usage", self.cli("report_paths "+suffix, success=False))
        self.assertIn("requires synth", self.cli("report_paths", success=False))
        self.assertIn("unmapped", self.cli("read_liberty examples/techlib/educational.lib; "
                      "read_verilog examples/and_gate.sv; synth; bitblast; aig; techmap 2; "
                      "report_paths", success=False))

    def test_held_out_does_not_choose_the_model(self):
        def case(depth, weighted):
            models = dict(depth=dict(hits=depth), weighted=dict(hits=weighted))
            stages = {key:models for key in ("word", "bit", "aig")}
            return dict(groups=dict(root_max=dict(stages=stages)))

        held_out = case(1, 20)
        chosen = compare_selection(case(4, 4), held_out)
        self.assertEqual(chosen["word"]["choices"]["root_max"], "depth")
        self.assertEqual(chosen["word"]["icache_hits"], 1)
        self.assertEqual(compare_selection(case(4, 5), held_out)["word"]["icache_hits"], 20)

    def test_unmatched(self):
        self.assertEqual(endpoint("__synth_logic._u9.ff/D", {"9":"reg:s3[0]"}), "reg:s3[0]")
        self.assertIsNone(endpoint("__synth_logic._u9.ff/RESET", {"9":"reg:s3[0]"}))
        self.assertIsNone(endpoint("__synth_sram0.ram/A_REN", {}))
        self.assertEqual(endpoint("__synth_sram0.ram/A_ADDR[3]", {}), "sram:__synth_sram0_addr[3]")
        checks = [dict(endpoint=f"q[{i}]", path_group="root", target_clock="root",
                       path_type="max", slack=i) for i in range(20)]
        values = {f"io:q[{i}]":i for i in range(19)}
        scores = {(s,m,"root","setup"):values for s in ("word","bit","aig")
                  for m in ("depth","weighted")}
        r = compare(checks, "root", "max", scores, {})["stages"]["word"]["weighted"]
        self.assertEqual(r["recall"], 0.95)
        self.assertEqual(r["unmatched"], ["q[19]"])
        with self.assertRaises(ValueError):
            compare(checks[:19]+[checks[0]], "root", "max", scores, {})


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
