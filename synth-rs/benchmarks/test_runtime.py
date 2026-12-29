"""Check P5 evidence against the archived P4 automatic mappings."""
import copy
import json
from pathlib import Path
import unittest

import runtime


def archive(name):
    return json.loads(Path(__file__).with_name(name).read_text())


class RuntimeTests(unittest.TestCase):
    def test_paired_runs(self):
        p4 = archive("adaptive-reference.json")
        p5 = archive("runtime-reference.json")
        self.assertEqual(p4["cli"], p5["p4"])
        self.assertEqual(p4["liberty"], p5["liberty"])
        self.assertEqual(p5["unchanged_rows"], len(p4["rows"]))
        expected = {f"{r['family']}-{r['width']}": r["mapped"] for r in p4["rows"]
                    if r["flow"] == "auto" and r["width"] <= 128}
        for row in p5["rows"]:
            self.assertEqual(expected.pop(row["case"]), row["mapped"])
            self.assertEqual(set(row["samples"]), {"p4", "serial", "parallel"})
            for samples in row["samples"].values():
                self.assertEqual(len(samples), 2)
                for sample in samples:
                    self.assertGreater(sample["synthesis_ms"], 0)
                    self.assertGreater(sample["peak_rss_kib"], 0)
        self.assertFalse(expected)

    def test_replay_checks_proof_timing_and_implementation(self):
        ref = archive("adaptive-reference.json")
        replay = copy.deepcopy(ref)
        row = replay["rows"][0]
        row.update(synthesis_ms=1, peak_rss_kib=2)
        runtime.validate(ref, replay)
        for key in ("mapped", "proof", "delay_ns", "area", "searches", "selected"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                row[key] = None
                runtime.validate(ref, replay)
            row[key] = ref["rows"][0][key]
