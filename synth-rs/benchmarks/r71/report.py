"""Summarize verified timing trials from the R71 measurement archive."""
import json
from pathlib import Path
import re
from statistics import median
import sys


def report(data):
    print("| Case | Jobs | Wall ms | Techmap ms | Peak MiB | Screened | Avoided |")
    print("|---|---:|---:|---:|---:|---:|---:|")
    for name, case in data["cases"].items():
        ref = case["reference"]
        search = re.fullmatch(r"timing search: k 4 trials (\d+) unavailable (\d+) changes (\d+) "
                              r"truncated (true|false) proof Equivalent \(UNSAT\)", ref["search"])
        if not search or not ref["checks"] or ref["area"] <= 0:
            raise ValueError(f"incomplete verification for {name}")
        trials = int(search[1])
        screened = case["audit"]["screened"]
        avoided = case["samples"]["1"][0]["avoided"]
        if case["audit"]["avoided"] or not 0 <= avoided <= screened <= trials:
            raise ValueError(f"invalid full audit for {name}")
        for key in ("stdout", "mapped", "endpoints"):
            if not re.fullmatch("[a-f0-9]{64}", ref[key]):
                raise ValueError(f"missing {key}")
        for jobs, rows in case["samples"].items():
            for row in rows:
                if (len(rows) != len(case["samples"]["1"]) or
                        not 0 < row["techmap_ns"] <= row["wall_ns"] or row["rss_kib"] <= 0 or
                        (jobs != "0" and (row["screened"], row["avoided"]) != (screened, avoided))):
                    raise ValueError(f"inconsistent measurements for {name}")
            wall = median(r["wall_ns"] for r in rows)/1e6
            techmap = median(r["techmap_ns"] for r in rows)/1e6
            peak = max(r["rss_kib"] for r in rows)/1024
            label = "R70" if jobs == "0" else jobs
            print(f"| {name} | {label} | {wall:.1f} | {techmap:.1f} | {peak:.1f} | "
                  f"{rows[0]['screened']} | {rows[0]['avoided']} |")


if __name__ == "__main__":
    report(json.loads(Path(sys.argv[1]).read_text()))
