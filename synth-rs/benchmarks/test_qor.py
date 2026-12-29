"""Offline checks of the P0 comparison and archived evidence."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import qor


def example(flow, value, width=32):
    return dict(flow=flow, family="add", width=width, rtl="same", status="ok",
                proof="equivalent", vectors=3, **dict.fromkeys(qor.METRICS, value))


class QorTests(unittest.TestCase):
    def test_paired_ratios_and_coverage(self):
        rows = [example("native", 1), example("abc", 2),
                example("native", 9, 64), example("abc", 3, 64),
                dict(example("native", 1, 128), status="unverified", proof="cec_timeout"),
                example("abc", 8, 128), example("abc", 1, 256)]
        summary = qor.summarize(rows)
        pair = summary["comparisons"]["native/abc"]
        self.assertEqual(pair["pairs"], 2)
        self.assertEqual(pair["area"], dict(median_ratio=1.75, wins=1, ties=0, losses=1))
        self.assertEqual(summary["coverage"]["native"]["meets_target"], 1)
        self.assertEqual(summary["comparisons"]["native/area"], {"pairs": 0})

    def test_invalid_pairs(self):
        a, b = example("native", 1), example("abc", 1)
        for bad in [a, dict(b, rtl="other"), dict(b, proof="cec_timeout"),
                    dict(b, delay_ns=float("nan")), dict(b, area=0)]:
            with self.assertRaises(ValueError):
                qor.summarize([a, bad])

    def test_constraints_and_vectors(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp)
            inputs, outputs, size = qor.prepare(path, "mux", 32)
            self.assertEqual((inputs, outputs, size), (131, 32, 261))
            sta = (path / "sta.tcl").read_text()
            self.assertNotIn("get_ports c*", sta)
            self.assertEqual(sta.count("set_input_transition 0.05"), 5)
            self.assertIn("set_load 5 [all_outputs]", sta)
            self.assertIn("set_load 0.005 y", (path / "test.sdc").read_text())
            before = (path / "vectors").read_text()
            qor.prepare(path, "mux", 32)
            self.assertEqual(before, (path / "vectors").read_text())

    def test_archive(self):
        report = json.loads(Path(__file__).with_name("qor-reference.json").read_text())
        rows = report["rows"]
        self.assertEqual(report["liberty"], qor.LIB_HASH)
        self.assertEqual(report["summary"], qor.summarize(rows))
        self.assertEqual({(r["family"], r["width"], r["flow"]) for r in rows},
                         {(*case, flow) for case in qor.CASES for flow in qor.FLOWS})
        with TemporaryDirectory() as tmp:
            path = Path(tmp)
            for r in rows:
                _, _, count = qor.prepare(path, r["family"], r["width"])
                self.assertEqual(r["rtl"], qor.run.digest(path / "rtl.sv"))
                if r["status"] == "ok":
                    self.assertEqual(r["vectors"], count)
                    self.assertAlmostEqual(r["adp"], r["area"] * r["delay_ns"], delta=1e-6)

    def test_load_repair_archive(self):
        def read(name):
            report = json.loads(Path(__file__).with_name(name).read_text())
            self.assertEqual(report["liberty"], qor.LIB_HASH)
            self.assertEqual(report["summary"], qor.summarize(report["rows"]))
            return {(r["family"], r["width"], r["flow"]): r for r in report["rows"]}

        old = read("qor-reference.json")
        new = read("load-repair-reference.json")
        self.assertEqual(old.keys(), new.keys())
        for case, row in new.items():
            before = old[case]
            self.assertEqual(row["rtl"], before["rtl"])
            if "mapped" in before:
                self.assertEqual(row["mapped"], before["mapped"], case)
            if row["flow"] == "native":
                self.assertGreater(row["vectors"], 0)
                self.assertLess(abs(row["native_ns"] - row["delay_ns"]), 0.000017, case)
                if before["status"] == "synthesis_error" and row["family"] != "mul":
                    self.assertEqual(row["status"], "ok")
                    self.assertGreater(row["load_repairs"], 0)
                else:
                    self.assertEqual(row["load_repairs"], 0)

    def test_carry_archive(self):
        def read(name):
            return json.loads(Path(__file__).with_name(name).read_text())

        report = read("carry-reference.json")
        rows = report["rows"]
        self.assertEqual(report["liberty"], qor.LIB_HASH)
        self.assertEqual(report["summary"], qor.summarize(rows))
        baseline = {(r["family"], r["width"]): r for r in read("load-repair-reference.json")["rows"]
                    if r["flow"] == "native"}
        self.assertEqual({(r["family"], r["width"], r["flow"]) for r in rows},
                         {(f, w, flow) for f in ("add", "alu") for w in qor.WIDTHS
                          for flow in qor.carry_flows()})
        for row in rows:
            old = baseline[row["family"], row["width"]]
            self.assertEqual(row["rtl"], old["rtl"])
            if row["flow"] == "ripple":
                self.assertEqual(row["mapped"], old["mapped"])
            if row["flow"] == "auto":
                options = row["candidates"]
                self.assertEqual(set(options), {"ripple", "prefix", "hybrid"})
                legal = [a for a in options if options[a]["slack_ns"] >= 0]
                if not legal:
                    self.assertEqual(row["status"], "infeasible")
                    self.assertNotIn("mapped", row)
                    continue
                self.assertEqual(row["selected"], min(legal, key=lambda a: options[a]["area"]))
                self.assertLessEqual(row["delay_ns"], 1)
                self.assertAlmostEqual(options[row["selected"]]["area"], row["area"])
            self.assertEqual(row["status"], "ok")
            self.assertEqual(row["vectors"], old["vectors"])
            if row["flow"] != "abc":
                self.assertAlmostEqual(row["native_ns"], row["delay_ns"], delta=0.000017)

    def test_adaptive_search_matches_constraints_and_preserves_closed_designs(self):
        def read(name):
            return json.loads(Path(__file__).with_name(name).read_text())

        report = read("adaptive-reference.json")
        rows = report["rows"]
        self.assertEqual(report["liberty"], qor.LIB_HASH)
        self.assertEqual(report["summary"], qor.summarize(rows))
        baseline = {(r["family"], r["width"], r["flow"]): r
                    for r in read("carry-reference.json")["rows"]}
        self.assertCountEqual([(r["family"], r["width"], r["flow"]) for r in rows], list(baseline))
        for r in rows:
            key = r["family"], r["width"], r["flow"]
            old = baseline[key]
            self.assertEqual(old["rtl"], r["rtl"])
            self.assertEqual(r["status"], "ok")
            if r["width"] < 256 or r["flow"] in ("abc", "ripple"):
                self.assertEqual(r["mapped"], old["mapped"])
            if r["flow"] == "abc":
                continue
            self.assertAlmostEqual(r["native_ns"], r["delay_ns"], delta=0.000017)
            for batch in r["searches"]:
                self.assertLessEqual(batch["timing"], 1024)
                self.assertLessEqual(batch["recovery"], 128)
            if r["flow"] == "auto":
                self.assertLessEqual(r["delay_ns"], 1.)
                self.assertEqual("retry" in r, key == ("alu", 256, "auto"))
                if "retry" in r:
                    self.assertFalse(any(c["feasible"] for c in r["candidates"].values()))
                    self.assertEqual(r["searches"][-1]["k"], 3)
                    self.assertEqual(r["selected"], r["retry"]["adder"])
                    self.assertAlmostEqual(r["area"], r["retry"]["area"])
                    self.assertTrue(r["retry"]["feasible"])
