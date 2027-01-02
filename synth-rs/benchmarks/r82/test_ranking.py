"""Offline controls for the R82 model split, pin joins and physical evidence."""
from copy import deepcopy
import unittest

from evaluate import HERE, check_fifo, frozen, metric, read, score
from model import ranking


class Ranking(unittest.TestCase):
    def test_sign_and_threshold(self):
        values = {"a": (20, 2), "b": (20, 75), "c": (20, 76)}
        self.assertEqual(ranking(values, "root_max", 1, 75), ["c", "a", "b"])
        self.assertEqual(ranking(values, "root_min", 1, 75), ["a", "b", "c"])
        self.assertEqual(ranking(values, "root_max"), ["a", "b", "c"])

    def test_missing_is_not_ranked(self):
        ids = [str(i) for i in range(20)]
        result = metric(ids[1:], ids)
        self.assertEqual(result["missing"], ["0"])
        self.assertEqual((result["hits"], result["mae"]), (19, 1))
        with self.assertRaises(ValueError):
            metric(ids+[ids[0]], ids)

    def test_frozen_holdout(self):
        models = frozen()
        self.assertEqual(models["overload"], (1, 75))
        data = read(HERE/"fifo.json.gz")
        check_fifo(data)
        views = {"typ/open/"+k: v for k, v in data["views"].items()}
        out = score(data, views, models, True)
        self.assertEqual(set(out), {"typ/open/routed/root_max", "typ/open/routed/root_min"})
        for group in out.values():
            self.assertEqual(group["bit/weighted"]["unmatched"], 0)
            for model in ("fanout", "overload"):
                row = group["bit/"+model]
                self.assertEqual(row["hits"] - group["bit/weighted"]["hits"],
                                 len(row["recovered"])-len(row["lost"]))

    def test_evidence_mutations(self):
        data = read(HERE/"fifo.json.gz")
        for key in ("source", "proof", "model", "duplicate", "route", "simulation", "constraint"):
            case = deepcopy(data)
            if key == "source":
                case["sources"].pop("cc_fifo.sv")
            elif key == "proof":
                case["samples"][1]["hashes"]["mapped.sv"] = "0"*64
            elif key == "model":
                case["model"] = "0"*64
            elif key == "duplicate":
                paths = case["views"]["cts"]["groups"]["root_min"]
                paths[1] = paths[0]
            elif key == "route":
                case["drc"] = 1
            elif key == "simulation":
                del case["simulation"]["routed"]
            else:
                del case["inputs"]["r82/fifo.sdc"]
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_fifo(case)


if __name__ == "__main__":
    unittest.main()
