"""Runner checks independent of Cargo, Icarus and benchmark timings."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import run


def example_log():
    bodies = {
        "bitblast": "word cells 7 bits 50 -> bit cells 74 bits 82",
        "rewrite": "replacements 7 local decisions 15",
        "sweep": "inputs 8 ANDs 19 -> 17 literals 47 -> 43 depth 7 -> 7 local decisions 48",
        "techmap": "library educational instances 19 bits 27 registers 0 area 19.75",
        "equiv": "bitblast -> active mapped",
    }
    lines = ["top: arbiter  ports: 3  signals: 8  word cells: 7  dffs: 0"]
    for stage in run.STAGES:
        lines.append(f"{stage}: {bodies.get(stage, 'stats')} proof Equivalent (UNSAT)")
        lines.append("  search: decisions 10/100 conflicts 2/100")
    return "\n".join(lines)


class RunnerTests(unittest.TestCase):
    def test_width_substitution_requires_exactly_one_marker(self):
        source = "module dut #(parameter W = 8)(); endmodule"
        self.assertIn("W = 128)", run.specialize(source, 128))
        for invalid in ["", source * 2, source.replace("8", "80")]:
            with self.assertRaises(ValueError):
                run.specialize(invalid, 128)
        with self.assertRaises(ValueError):
            run.specialize(source, 0)

    def test_separate_proof_and_local_metrics(self):
        result = run.metrics(example_log(), "arbiter")
        self.assertEqual(result["proofs"], 11)
        self.assertEqual(result["stage_decisions"], 110)
        self.assertEqual(result["local_decisions"], 63)
        self.assertEqual(result["stage_conflicts"], 22)
        self.assertEqual(result["aig_ands"], 17)
        self.assertEqual(result["area"], 19.75)

    def test_incomplete_or_malformed_reports_fail(self):
        log = example_log()
        for old, new in [
            ("Equivalent (UNSAT)", "Unknown"),
            ("techmap:", "missing:"),
            ("active mapped", "active AIG"),
            ("word cells: 7", "word cells: ?"),
            ("area 19.75", "area NaN"),
            ("  search:", "  omitted:"),
            ("local decisions", "local missing"),
        ]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                run.metrics(log.replace(old, new, 1), "arbiter")

    @patch.object(run, "run")
    def test_simulation_requires_expected_case(self, _run):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            for invalid in ["", "PASS: arbiter W=32 checks=322", "PASS: arbiter W=8 checks=274\nFAIL"]:
                (directory / "mapped.log").write_text(invalid)
                with self.assertRaises(ValueError):
                    run.simulate(directory, "arbiter", 8, True, 60)


if __name__ == "__main__":
    unittest.main()
