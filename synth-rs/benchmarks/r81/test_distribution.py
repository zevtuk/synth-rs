"""Structural and decision counterexamples, independent of OpenROAD."""
from copy import deepcopy
import gzip
import json
import unittest

from decision import HERE, ROUTED, decisions, regressions, validate_pair
from connectivity import compare
from distribute import BUF, LIMIT, PREFIX, RESET, morton, plan, verify


class Distribution(unittest.TestCase):
    def test_reset_contraction(self):
        before = dict(ports={RESET: dict(bits=[2], direction="input")},
                      cells={"ff": dict(type="sg13g2_dfrbpq_1", connections={"RESET_B": [2]})})
        after = deepcopy(before)
        after["cells"][PREFIX+"node"] = dict(type=BUF, connections={"A": [2], "X": [3]})
        after["cells"]["ff"]["connections"]["RESET_B"] = [3]
        plans = {RESET: ({"node": None}, {"ff/RESET_B": "node"})}
        verify(before, deepcopy(after), plans, buffer=BUF)
        for edit in ("short", "bypass", "polarity", "direction"):
            case = deepcopy(after)
            buf = case["cells"][PREFIX+"node"]
            if edit == "short":
                buf["connections"]["A"] = [3]
            elif edit == "bypass":
                case["cells"]["ff"]["connections"]["RESET_B"] = [2]
            elif edit == "direction":
                case["ports"][RESET]["direction"] = "output"
            else:
                buf["type"] = "sg13g2_inv_4"
            with self.assertRaises(ValueError):
                verify(before, case, plans, buffer=BUF)

    def test_cts_dummy_has_no_output(self):
        graph = dict(ports={}, cells={})
        for kind in ("sg13g2_inv_2", "sg13g2_inv_4"):
            pins = {"A": [2]}
            other = dict(ports={}, cells={"clkload43": dict(type=kind, connections=pins)})
            self.assertEqual(compare(graph, other)["dummy"], 1)
            pins["Y"] = [3]
            with self.assertRaises(ValueError):
                compare(graph, other)

    def test_grouping_is_deterministic(self):
        positions = {f"u{i}": morton(i % 7, i // 7) for i in range(300)}
        cells = {key: dict(connections={"SET_B": [2]}) for key in positions}
        graph = dict(cells=cells, ports={RESET: dict(bits=[2])})
        expected = plan(graph, [RESET], positions)
        graph["cells"] = dict(reversed(cells.items()))
        self.assertEqual(expected, plan(graph, [RESET], positions))
        parents, leaves = expected[RESET]
        self.assertEqual(len(leaves), len(cells))
        self.assertLessEqual(list(parents.values()).count(None), LIMIT)
        cells["u0"]["connections"]["CLK"] = [2]
        with self.assertRaises(ValueError):
            plan(graph, [RESET], positions)

    def test_each_view_can_veto_an_improvement(self):
        view = dict(slack={"root_setup": -1, "bank1_REN_hold": 1, "recovery": 2, "removal": 1},
                    violations=dict(cap=8, slew=5), missing_on_paths=[], annotation=dict(partial=0))
        base = dict(views={k: deepcopy(view) for k in ROUTED}, drc=0, drc_types={},
                    loads={"routed": {RESET: {"pf": 17}}})
        trial = deepcopy(base)
        trial["loads"]["routed"][RESET]["pf"] = .4
        for row in trial["views"].values():
            row["slack"]["root_setup"] = .5
        self.assertEqual(regressions(base, trial), [])
        for key in ROUTED:
            for arc in ("bank1_REN_hold", "recovery", "removal"):
                candidate = deepcopy(trial)
                candidate["views"][key]["slack"][arc] -= .1
                self.assertEqual(regressions(base, candidate), [key+" "+arc])
        trial["drc_types"] = {"Short": 1}
        self.assertIn("router shorts", regressions(dict(base, drc=2), dict(trial, drc=1)))
        trial["drc_types"] = {}
        trial["drc"] = 1
        self.assertEqual(regressions(base, trial), ["routing violations"])


class Archive(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with gzip.open(HERE/"observations.json.gz") as stream:
            cls.data = json.load(stream)

    def test_selection(self):
        for top, choice in decisions(self.data).items():
            self.assertEqual(choice["selected"], "base")
            self.assertEqual(choice["flat_sha256"], self.data["base"][top]["views"]["typ/open/flat"]["netlist"])

    def test_fail_closed(self):
        base = self.data["base"]["icache"]
        for edit in ("hash", "proof", "simulation", "load", "corner", "sdc"):
            row = deepcopy(self.data["trial"]["icache"])
            if edit == "hash":
                row["repair"]["candidate"] = "0"*64
            elif edit == "proof":
                row["repair"]["proof"]["buffers"] -= 1
            elif edit == "simulation":
                row["repair"]["simulation"].pop()
            elif edit == "load":
                row["loads"]["global"][RESET]["loads"] += 1
            elif edit == "corner":
                del row["views"]["slow/functional/routed"]
            else:
                row["sdc"] = "0"*64
            with self.assertRaises(ValueError):
                validate_pair("icache", base, row)


if __name__ == "__main__":
    unittest.main()
