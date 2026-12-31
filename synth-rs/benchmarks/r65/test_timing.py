"""Fault regressions for the R65 report and clock checks."""
import unittest

from run import GATE, LATCH, coverage, pin_load_only, slack, topology


def module():
    def cell(kind, **pins):
        return {"type": kind, "connections": {k: [v] for k, v in pins.items()}}

    cells = {
        GATE: cell("sg13g2_and2_1", A=2, B=3, X=4),
        LATCH: cell("sg13g2_dllrq_1", GATE_N=2, Q=3, RESET_B="1"),
        "tie": cell("sg13g2_tiehi", L_HI=5),
        "mux": cell("sg13g2_mux2_1", S=5, A0=9, A1=5, X=6),
        "ff": cell("sg13g2_dfrbpq_1", CLK=4, D=6),
        "__synth_sram0.ram": cell("RM_IHPSG13_1P_256x32_c2_bm_bist", A_CLK=2, A_BIST_EN="0"),
    }
    for n in range(4):
        cells[str(n)] = cell("sg13g2_dfrbpq_1", CLK=2, D=9)
    return {"cells": cells, "ports": {"clk_i": {"bits": [2]}, "out": {"bits": [5, 9]}}}


class Checks(unittest.TestCase):
    def test_wrong_clock_or_test_mode(self):
        for key, pin, value in [(GATE, "B", 2), ("ff", "CLK", 2), ("__synth_sram0.ram", "A_CLK", 4),
                                ("__synth_sram0.ram", "A_BIST_EN", "1")]:
            m = module()
            m["cells"][key]["connections"][pin] = [value]
            with self.assertRaises(ValueError):
                topology(m, 1, (32,))

    def test_unconstrained(self):
        m = module()
        constants = topology(m, 1, (32,))
        report = "Warning: There are 2 unconstrained endpoints.\n  ff/D\n  out[0]\n"
        self.assertEqual(coverage(report, m, constants), 2)
        for invalid in [report.replace("[0]", "[1]"), report.replace("ff/D", "0/D"),
                        report + "Warning: missing clock", "Warning: timing loop"]:
            with self.assertRaises(ValueError):
                coverage(invalid, m, constants)

    def test_path_evidence(self):
        text = "Path Type: max\nA_DIN[3]\n -1.125 slack (VIOLATED)\n 0.123 slack (MET)"
        self.assertEqual(slack(text, "max", "A_DIN"), -1.125)
        for invalid in ["No paths found", text.replace("max", "min"), text.replace("DIN", "DOUT")]:
            with self.assertRaises(ValueError):
                slack(invalid, "max", "A_DIN")

    def test_wire_load_projection_preserves_tables(self):
        lib = ('  default_wire_load : "1k";\n  default_wire_load_selection : "routing";\n'
               '  wire_load ("1k") {}\n  cell (and2) {}\n')
        self.assertTrue(pin_load_only(lib).endswith(lib[lib.index("  wire_load ("):]))
        with self.assertRaises(ValueError):
            pin_load_only('cell (and2) {}')


if __name__ == "__main__":
    unittest.main()
