"""Trace integrity tests for the benchmark flow."""

import unittest

import profiling

TRACE = """sweep: ANDs 9 -> 8 candidates 2 merges 1 rejected 1 local decisions 5 proof Equivalent (UNSAT)
  search: decisions 6/1000000 conflicts 3/100000
M10_PASS 1 sweep 100 ok
M10_SAT 1 1 SAT 10 9 25 3 0 1 2 1 0 0 0 1000000 100000 4000000
M10_PROP 1 1 4 5 1 0 0 0 0 1 0 0 0 0 0 0
M10_SAT 1 2 UNSAT 11 9 25 2 1 1 2 1 0 0 0 1000000 100000 4000000
M10_PROP 1 2 4 5 1 0 0 0 0 1 0 0 0 0 0 0
M10_SAT 1 3 UNSAT 12 12 35 6 3 1 2 1 2 5 0 1000000 100000 4000000
M10_PROP 1 3 4 5 1 0 0 0 0 1 0 0 0 0 0 0
""" + "".join(f"M10_SWEEP 1 {k} {2 if k in profiling.PREPARE else 1} 1\n"
              for k in profiling.PREPARE + profiling.REPLAY)


def checked(log):
    passes = profiling.parse(log, "sweep")
    profiling.validate(log, passes, ["sweep"])
    return passes


class ProfileTests(unittest.TestCase):
    def test_local_witness_and_proofs(self):
        other = TRACE.replace("SAT 10 ", "SAT 20 ")
        row, = profiling.summarize([checked(TRACE), checked(other)])
        self.assertEqual((row["queries"], row["sat"], row["local_queries"]), (3, 1, 2))
        self.assertEqual((row["solver_median_ns"], row["local_median_ns"]), (38, 26))
        self.assertEqual((row["decisions"], row["conflicts"]), (11, 4))
        self.assertEqual(row["phases"]["cones"], {"calls": 2, "median_ns": 1})
        self.assertEqual(row["phases"]["refine"]["calls"], 1)

    def test_no_candidates_requires_no_phase_records(self):
        log = TRACE.split("M10_SAT", 1)[0].replace(
            "candidates 2 merges 1 rejected 1 local decisions 5",
            "candidates 0 merges 0 rejected 0 local decisions 0")
        log += "M10_SAT 1 1 UNSAT 12 12 35 6 3 1 2 1 2 5 0 1000000 100000 4000000\n"
        log += "M10_PROP 1 1 4 5 1 0 0 0 0 1 0 0 0 0 0 0\n"
        self.assertEqual(checked(log)[0]["local_count"], 0)
        with self.assertRaises(ValueError):
            checked(log + "M10_SWEEP 1 cones 1 10\n")

    def test_propagation_reconciliation(self):
        other = TRACE.replace("M10_PROP 1 1 4", "M10_PROP 1 1 6")
        row, = profiling.summarize([checked(TRACE), checked(other)])
        self.assertEqual(row["propagation"]["median_ns"], 13)
        self.assertEqual(row["propagation"]["ternary"]["moved"], 3)
        line = next(l for l in TRACE.splitlines() if l.startswith("M10_PROP"))
        for bad in ["", line + "\n" + line, line.replace("1 1 4", "1 1 11"),
                    line.replace("1 1 4", "1 2 4"), line.replace("4 5 1", "4 5 2"),
                    line.replace("1 0 0 0 0 1", "1 1 0 0 0 0")]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                checked(TRACE.replace(line, bad))

    def test_bad_records(self):
        for old, new in [
            ("1 sweep", "2 sweep"), ("100 ok", "32 ok"), ("100 ok", "100 error"),
            ("cones 2", "cones 1"), ("views 2", "cones 2"), ("refine 1", "refine 2"),
            ("1 2 UNSAT", "1 1 UNSAT"), ("1 2 UNSAT", "2 2 UNSAT"),
            ("1 3 UNSAT", "1 3 SAT"), ("1 1 SAT", "1 1 E_LIMIT"),
            ("4000000", "0"), ("decisions 6", "decisions 7"),
            ("rejected 1", "rejected 0"), ("local decisions 5", "local decisions 6"),
        ]:
            with self.subTest(new=new), self.assertRaises(ValueError):
                checked(TRACE.replace(old, new, 1))
        with self.assertRaises(ValueError):
            checked(TRACE.rsplit("M10_SAT", 1)[0])

    def test_query_size_drift(self):
        with self.assertRaises(ValueError):
            profiling.summarize([checked(TRACE), checked(TRACE.replace("9 25", "9 26"))])
