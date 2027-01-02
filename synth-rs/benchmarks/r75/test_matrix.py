"""The qualification audit must reject false passes and distinguish solver outcomes."""
from copy import deepcopy
from hashlib import sha256
from random import Random
import json
import unittest

from report import check
from run import HERE, classify, inventory, current_results


class Matrix(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = {c["id"]: c for c in inventory()}
        cls.data = json.loads((HERE/"reference.json").read_text())

    def test_missing_proof(self):
        with self.assertRaises(ValueError):
            classify("native", 0, "R66_V1 2 1 main 1 2 frontend", "")

    def test_wall_timeout(self):
        trace = "\n".join(f"R66_V1 2 1 main 1 2 {name}" for name in
                          ["frontend", "word.lower", "bitblast", "aig.build"])
        stages = classify("native", None, trace, "")["stages"]
        self.assertEqual(stages["proof"], "timeout")
        self.assertEqual(stages["mapping"], "blocked")
        self.assertEqual(self.data["prim_max_tree"]["results"]["slang"]["stages"]["proof"],
                         "unknown")

    def test_changed_simulation(self):
        data = deepcopy(self.data["cond_op"])
        data["results"]["native"]["simulation"]["sha256"] = "0"*64
        with self.assertRaises(ValueError):
            check(self.cases["cond_op"], data, "native")

    def test_yosys_assertions_are_separate_from_source_simulation(self):
        name = "lhs_concat_dynamic"
        data = current_results()[name]
        self.assertIsNone(data["source"])
        for front, row in data["results"].items():
            self.assertEqual(row["oracle"], "Yosys lhs_concat_dynamic.ys")
            self.assertIsNone(check(self.cases[name], data, front))
            row["simulation"]["sha256"] = "0"*64
            with self.assertRaises(ValueError):
                check(self.cases[name], data, front)

    def test_axi_package_models(self):
        # Independent two-state models for the fixed R75 wrapper ports.
        current = current_results()
        order = [1, 0, 2, 3]  # EXOKAY, OKAY, SLVERR, DECERR
        responses = [max(a, b, key=order.index) for a in range(4) for b in range(4)]
        inputs = [0, (1 << 20)-1] + [1 << i for i in range(20)]
        rng = Random(75)
        inputs.extend(rng.getrandbits(20) for _ in range(128))
        addresses = []
        for value in inputs:
            addr, beat = divmod(value, 16)
            addresses.append(addr if not beat else ((addr & ~3) + 4*beat) & 0xffff)
        for name, width, values in [("axi_response", 2, responses), ("axi_increment", 16, addresses)]:
            row = current[name]
            self.assertIsNone(check(self.cases[name], row, "slang"))
            bits = "\n".join(f"{value:0{width}b}" for value in values)
            self.assertEqual(row["source"], dict(vectors=len(values), sha256=sha256(bits.encode()).hexdigest()))

    def test_false_downstream_pass(self):
        data = deepcopy(self.data["picorv32"])
        data["results"]["slang"]["stages"]["parse"] = "pass"
        with self.assertRaises(ValueError):
            check(self.cases["picorv32"], data, "slang")


if __name__ == "__main__":
    unittest.main()
