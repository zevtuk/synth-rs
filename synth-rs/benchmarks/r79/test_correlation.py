"""Run against archived observations without a PDK installation or physical tools."""
from copy import deepcopy
import gzip
import json
import unittest

from connectivity import compare
from report import HERE, STAGES, audit, baseline, rank_error


class Correlation(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with gzip.open(HERE/"observations.json.gz") as f:
            cls.row = json.load(f)["icache"]
        cls.ref = baseline("icache")["reference"]

    def test_misses_stay_in_denominator(self):
        result = rank_error([*range(1, 21), 0], list(range(19))+[25])
        self.assertEqual(result, dict(hits=18, unmatched=1, mae=2, worst_rank=21))
        with self.assertRaises(ValueError):
            rank_error([0, 0], list(range(20)))

    def test_clock_corner_annotation_and_arc_checks(self):
        for key in ("clock", "lib", "annotation", "macro", "reset", "alias", "corner"):
            with self.subTest(key=key):
                views = self.row["views"].copy()
                name = "slow/functional/routed"
                v = views[name] = deepcopy(views[name])
                if key == "clock":
                    v["gated"] -= 1
                elif key == "lib":
                    v["libraries"].popitem()
                elif key == "annotation":
                    v["annotation"] = None
                elif key == "macro":
                    del v["slack"]["bank2_DOUT_hold"]
                elif key == "reset":
                    del v["slack"]["recovery"]
                elif key == "alias":
                    v["groups"]["root_min"][1] = v["groups"]["root_min"][0]
                else:
                    del views[name]
                with self.assertRaises(ValueError):
                    audit("icache", dict(self.row, views=views), self.ref, STAGES)

    def test_buffer_contraction_rejects_reset_and_clock_edits(self):
        before = dict(ports={"clk": dict(direction="input", bits=[3])},
                      cells={"ff": dict(type="ff", connections={"CK": [3], "R": ["1"]})})
        after = deepcopy(before)
        after["cells"]["buf"] = dict(type="sg13g2_buf_4", connections={"A": [3], "X": [4]})
        pins = after["cells"]["ff"]["connections"]
        pins["CK"] = [4]
        self.assertEqual(compare(before, after)["buffers"], 1)
        for pin, bad in (("R", ["0"]), ("CK", [5])):
            old = pins[pin]
            pins[pin] = bad
            with self.assertRaises(ValueError):
                compare(before, after)
            pins[pin] = old


if __name__ == "__main__":
    unittest.main()
