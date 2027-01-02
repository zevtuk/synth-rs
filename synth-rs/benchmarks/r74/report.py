"""Replay cache states, proof counts, exports and batch admission from saved samples."""
import json
from pathlib import Path
from statistics import median
import sys

from batch import slots


def require(ok, what):
    if not ok:
        raise ValueError(what)


def report(latency, throughput):
    rows = latency["samples"]
    states = dict(clean=None, cold="miss", warm="hit", edit="miss", clean_edit=None)
    reference = json.loads((Path(__file__).resolve().parents[1]/"r72/reference.json").read_text())
    require(rows["clean"]["hashes"] == reference[latency["case"]]["hashes"], "stale baseline")
    require(rows["clean"]["hashes"]["core_mapped.sv"] != rows["edit"]["hashes"]["core_mapped.sv"],
            "edit made no difference")
    require(rows["cold"]["cache_bytes"] == rows["warm"]["cache_bytes"] > 0 and
            rows["edit"]["cache_bytes"] > rows["warm"]["cache_bytes"], "cache inventory")
    timings = {}
    for name, state in states.items():
        row = rows[name]
        clean = rows["clean_edit" if "edit" in name else "clean"]
        require(row["state"] == state and 0 < row["select_ns"] <= row["wall_ns"], name)
        require(all(row[k] == clean[k] for k in ("hashes", "queries", "top")), name)
        timings[name] = dict(wall_s=round(row["wall_ns"]/1e9, 3),
                             selection_s=round(row["select_ns"]/1e9, 4),
                             peak_mib=round(row["rss_kib"]/1024, 1), queries=row["queries"],
                             speedup=round(clean["wall_ns"]/row["wall_ns"], 4))

    baseline = throughput["samples"][0]["results"]
    grouped = {}
    for i, sample in enumerate(throughput["samples"]):
        case = "clean" if i == 0 else "cold" if i == 1 else "warm"
        expected = [] if i == 0 else ["cover.cache.miss" if i == 1 else "cover.cache.hit"]
        n = len(throughput["order"])
        count = slots(sample["jobs"], sample["memory_mib"], sample["reserve_mib"], n)
        results = sample["results"]
        require(count == sample["slots"] and len(results) == n, "admission")
        require(n*1e9/sample["wall_ns"] == sample["designs_per_s"], "throughput")
        peak = sum(sorted((r["rss_kib"] for r in results), reverse=True)[:count])
        require(peak == sample["child_peak_upper_kib"], "memory")
        for row, clean in zip(results, baseline, strict=True):
            require(row["cache"] == expected and row["hashes"] == clean["hashes"]
                    and row["queries"] == clean["queries"], "changed batch")
        grouped.setdefault(f"{case}-{count}", []).append(sample)
    require({k: len(v) for k,v in grouped.items()} ==
            {"clean-1": 1, "cold-1": 1, "warm-1": 3, "warm-2": 3, "warm-4": 3}, "missing sample")
    batches = {key: dict(wall_s=round(median(r["wall_ns"] for r in group)/1e9, 3),
                         designs_per_s=round(median(r["designs_per_s"] for r in group), 3),
                         child_peak_upper_mib=round(max(r["child_peak_upper_kib"] for r in group)/1024, 1))
               for key, group in grouped.items()}
    return dict(latency=timings, batches=batches)


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    print(json.dumps(report(json.loads((folder/"latency.json").read_text()),
                            json.loads((folder/"throughput.json").read_text())), indent=2))
