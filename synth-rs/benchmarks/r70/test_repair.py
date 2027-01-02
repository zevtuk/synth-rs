"""Offline distribution and equivalence regressions."""
from collections import Counter
from copy import deepcopy
import json
from tempfile import TemporaryDirectory
from pathlib import Path
import unittest

from repair import BUF, PREFIX, HERE, GATE, tree, verify, select, rewrite
from qualify_trees import library, electrical


def cell(kind, **pins):
    return dict(type=kind, connections={k: [v] for k, v in pins.items()})


class Distribution(unittest.TestCase):
    def test_balance(self):
        self.assertGreater(library(), 0)
        for count in (17, 256, 257, 2154, 2539, 4097):
            sinks = [f"u{i}/CLK" for i in range(count)]
            parents, leaves = tree("clk", sinks)
            self.assertEqual((parents, leaves), tree("clk", sinks[::-1]))
            self.assertEqual(set(leaves), set(sinks))
            loads = Counter([*parents.values(), *leaves.values()])
            self.assertEqual(set(loads), set(parents) | {None})
            self.assertLessEqual(max(loads.values()), 16)
            depths = set()
            for node in leaves.values():
                depth = 0
                while node:
                    depth += 1
                    self.assertLessEqual(depth, 4)
                    node = parents[node]
                depths.add(depth)
            self.assertEqual(len(depths), 1)
        with self.assertRaises(ValueError):
            tree("clk", ["duplicate"]*20)

    def test_driver_limits(self):
        with TemporaryDirectory() as folder:
            work = Path(folder)
            (work / "latency.rpt").write_text("Clock gated\n0.1 network latency a\n"
                                             "  0.2 network latency b\n")
            for count, cap, slew in [(16, 0.2, 0.5), (17, 0.2, 0.5), (16, 0.31, 0.5),
                                     (16, 0.2, 2.6)]:
                (work / "sta.log").write_text(f"b/X ^ 0.1:0.2 v 0.2:{slew}\nR70 complete\n")
                (work / "loads.rpt").write_text(f"Net x\n Total capacitance: 0.1-{cap}\n"
                                               f" Number of drivers: 1\n Number of loads: {count}\n"
                                               " b/X output (sg13g2_buf_1)\n")
                if count == 16 and cap == 0.2 and slew == 0.5:
                    self.assertEqual(electrical(work, ["b/X"], True)["drivers"]["b/X"]["loads"], 16)
                else:
                    with self.assertRaises(ValueError):
                        electrical(work, ["b/X"], True)

    def test_evidence(self):
        for name in ("default", "icache"):
            evidence = json.loads((HERE / f"{name}.json").read_text())
            before, after = evidence["before"], evidence["after"]
            self.assertEqual(before["slack_ns"].keys(), after["slack_ns"].keys())
            self.assertEqual(after["gate_violations"], [])
            self.assertLess(after["violating_pins_by_check"], before["violating_pins_by_check"])
            for driver in after["drivers"].values():
                self.assertLessEqual(driver["loads"], 16)
                self.assertLessEqual(driver["cap_pf"], 0.3)
                self.assertLessEqual(driver["slew_ns"], 2.5074)
            # The slang CI leg has just generated fresh verified R64 assemblies.
            source = HERE.parents[1] / "build/r64" / name / "core_mapped.sv"
            if source.exists():
                text = source.read_text()
                choice = select(text, name)
                self.assertEqual(choice, evidence["choice"])
                mapped, plans = rewrite(text, choice, before["gated_flops"])
                self.assertEqual(len(plans[GATE][1]), before["gated_flops"])
                drivers = set(plans)
                for parents, _ in plans.values():
                    first = mapped.index(BUF + " " + next(iter(parents)) + " ")
                    for node in parents:
                        drivers.add(PREFIX + node + "/X")
                        self.assertLess(mapped.index("wire " + node + "_x"), first)
                self.assertEqual(drivers, set(after["drivers"]))

    def test_equivalence(self):
        before = dict(ports={"clk": dict(direction="input", bits=[2])},
                      cells={"gate": cell("and", A=2, B="1", X=3),
                             "ff": cell("dff", CLK=3, D=2)})
        after = deepcopy(before)
        after["cells"][PREFIX+"b"] = cell(BUF, A=3, X=4)
        after["cells"]["ff"]["connections"]["CLK"] = [4]
        plans = {"gate/X": ({"b": None}, {"ff/CLK": "b"})}
        verify(before, deepcopy(after), plans)
        for inst, replacement in [
                ("gate", cell("and", A=2, B="0", X=3)),
                ("ff", cell("dff", CLK=3, D=2)),
                ("ff", cell("dff", CLK=4, D=4)),
                (PREFIX+"b", cell("inv", A=3, X=4)),
                (PREFIX+"b", cell(BUF, A=4, X=4)),
                (PREFIX+"b", cell(BUF, A=2, X=4))]:
            bad = deepcopy(after)
            bad["cells"][inst] = replacement
            with self.assertRaises(ValueError):
                verify(before, bad, plans)


if __name__ == "__main__":
    unittest.main()
