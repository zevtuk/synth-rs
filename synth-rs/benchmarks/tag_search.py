#!/usr/bin/env python3
"""Collect the M11.3–4 test-only conflict and branching study."""

import csv
import json
from pathlib import Path
import subprocess
import tempfile

import run

EVIDENCE = run.ROOT.parent / "docs/synth-rs/m11"
BINS = "width_1 width_2 width_3 width_4_8 width_9_16 width_17_32 width_33_plus".split()
HEADER = ("width policy outcome decisions required optional fallback conflicts "
          "learned_conflicts fallback_conflicts max_conflict_level nonchronological_jumps "
          "learned_clauses learned_literals widest watch_visits longer_visits").split() + BINS
WIDE = "Structural Full OneSplit Positive OppositeAndConstants Compact".split()
NARROW = WIDE + "Prefix Splits Opposite WithoutOpposite Pairs Constants PairSplits ConstantSplits".split()


def validate(records):
    baseline = json.loads((EVIDENCE / "baseline.json").read_text())["cases"]
    controls = {}
    for line in (EVIDENCE / "controls.txt").read_text().splitlines():
        if " simulation " in line:
            fields = line.split()
            controls[int(fields[1])] = tuple(map(int, fields[-2:]))
    expected = {(w, p) for w in (4, 8, 16, 64) for p in (NARROW if w <= 8 else WIDE)}
    for fields in records:
        row = dict(zip(HEADER, fields, strict=True))
        for k in HEADER:
            if k not in ("policy", "outcome"):
                if not row[k].isdecimal():
                    raise ValueError(f"invalid {k}")
                row[k] = int(row[k])
        w, name = row["width"], row["policy"]
        if (w, name) not in expected:
            raise ValueError(f"unexpected or duplicate {w} {name}")
        expected.remove((w, name))
        if (sum(row[k] for k in BINS) != row["learned_clauses"]
                or row["decisions"] != row["required"] + row["optional"] + row["fallback"]
                or row["conflicts"] != row["learned_clauses"] + 1
                or row["longer_visits"] > row["watch_visits"]
                or max(row["learned_conflicts"], row["fallback_conflicts"]) > row["conflicts"]):
            raise ValueError(f"inconsistent counts for {w} {name}")
        verdict = "UNSAT"
        if name == "Structural":
            old = baseline[f"tag_match_{w}"]
            for k in row.keys() & old.keys():
                if row[k] != old[k]:
                    raise ValueError(f"baseline drift at {w} {k}")
            if old["verdict"].startswith("unknown"):
                verdict = old["verdict"].removeprefix("unknown (").removesuffix(")")
        if row["outcome"] != verdict:
            raise ValueError(f"unexpected verdict for {w} {name}")
        if name == "Full" and (row["decisions"], row["conflicts"]) != controls[w]:
            raise ValueError(f"simulation control drift at {w}")
    if expected:
        raise ValueError(f"missing measurements {sorted(expected)}")


def main():
    output = subprocess.check_output(
        ["cargo", "test", "--release", "--locked", "-p", "passes", "--lib",
         "tag_tests::branching", "--", "--include-ignored", "--nocapture", "--test-threads=1"],
        cwd=run.ROOT, text=True)
    records = [line.split("M11_SEARCH ", 1)[1].split(",")
               for line in output.splitlines() if "M11_SEARCH " in line]
    validate(records)
    (run.ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="tag-search.", dir=run.ROOT / "build"))
    (work / "tests.log").write_text(output)
    with (work / "search.csv").open("w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(HEADER)
        writer.writerows(sorted(records, key=lambda r: (int(r[0]), r[1])))
    print(f"Validated {len(records)} searches in {work / 'search.csv'}")


if __name__ == "__main__":
    main()
