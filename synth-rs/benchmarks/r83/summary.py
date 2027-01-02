"""Audit the archived R83 controls and summarize three paired runs."""
import json
from statistics import median

from qualify import HERE, LIB, NAME, case, current_results, digest, oracle
from report import check


def audit(data):
    tree = case()
    row = current_results()[NAME]
    check(tree, row, "slang")
    passed = row["results"]["slang"]
    if (data["manifest"] != digest(HERE.parent/"r75/manifest.json")
            or data["library"] != digest(LIB)
            or data["mapped"] != passed["mapped_sha256"]
            or not data["simulation"] == passed["simulation"] == row["source"] == oracle(tree)):
        raise ValueError("R75 inputs or outputs changed")
    transcript = "\n".join(data["transcript"])
    if not all(s in transcript for s in ("max_bits 1000000 proof Equivalent (UNSAT)",
                                         "active mapped proof Equivalent (UNSAT)",
                                         "partitions: 2548 reused 2488 shared SAT budget",
                                         "decisions 142/1000000 conflicts 172/100000 learned_literals 231/4000000")):
        raise ValueError("missing checked proof or limits")
    limited = data["limited"]
    if (limited["proof"] != "unknown" or limited["learned_literals"] != 1
            or "partition " not in limited["diagnostic"]
            or "max_learned_literals exhausted" not in limited["diagnostic"]):
        raise ValueError("missing exhaustion control")
    mutant = data["mutation"]
    if (mutant["sha256"] == data["mapped"] or mutant["verdict"] != "SAT"
            or (mutant["values"], mutant["valid"], mutant["expected"], mutant["observed"]) != (0, 0, 0, 1)
            or mutant["replay"] != "VECTOR "+"0"*13+"1"):
        raise ValueError("missing counterexample replay")
    for key, expected in (("before", ("unknown", 0, 0, 1, 39973, 25226, 3999701)),
                          ("after", ("pass", 2548, 2488, 60, 142, 172, 231))):
        runs = data[key]
        fields = ("proof", "partitions", "reused", "queries", "decisions", "conflicts", "learned_literals")
        if len(runs) != 3 or any(tuple(r[f] for f in fields) != expected or r["bits"] != 5165
                                or not 0 < r["search_ns"] <= r["word_ns"] <= r["wall_ns"]
                                or r["rss_kib"] <= 0 for r in runs):
            raise ValueError("inconsistent "+key+" measurements")


def render(data):
    audit(data)
    print("| Checker | Result | CLI ms | Word proof ms | SAT ms | Peak MiB | Searches | Decisions | Conflicts | Learned literals |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for label, runs in [("Whole miter", data["before"]), ("Partitioned", data["after"])]:
        times = [median(r[f] for r in runs)/1e6 for f in ("wall_ns", "word_ns", "search_ns")]
        peak = max(r["rss_kib"] for r in runs)/1024
        r = runs[0]
        print(f"| {label} | {r['proof']} | {times[0]:.1f} | {times[1]:.2f} | {times[2]:.3f} | "
              f"{peak:.1f} | {r['queries']} | {r['decisions']} | {r['conflicts']} | {r['learned_literals']} |")


if __name__ == "__main__":
    render(json.loads((HERE/"results.json").read_text()))
