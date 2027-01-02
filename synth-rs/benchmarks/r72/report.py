"""Validate the archived CPU and CUDA runs and report inclusive medians offline."""
from collections import defaultdict
import gzip
import json
from pathlib import Path
from statistics import median
import sys
from workload import exhaustive

HERE = Path(__file__).resolve().parent
FIELDS = ("cpu", "pack", "upload", "launch", "sync", "download", "verify", "unchecked", "checked")


def batches(lines, count):
    tag, setup, buffers, free0, free1, total, model = lines[-1].split(maxsplit=6)
    groups = defaultdict(list)
    for line in lines[:-1]:
        n, rep, cpu, *parts = map(int, line.split())
        if (len(parts) != 6 or min(cpu, *parts) < 0 or rep != len(groups[n])-1
                or sum(parts) <= 0):
            raise ValueError(f"invalid timing row {line}")
        groups[n].append([cpu, *parts, sum(parts[:-1]), sum(parts)])
    sizes = [count, 1, 32, 256, 1024, 4096, 16384, 65536, 262144, 1048576]
    if (tag != "device" or int(buffers) != 4*max(sizes) or int(setup) <= 0
            or list(groups) != sizes or any(len(v) != 22 for v in groups.values())):
        raise ValueError("missing device, buffer or repetition")
    rows = {n: dict(zip(FIELDS, map(median, zip(*samples[1:])), strict=True))
            for n, samples in sorted(groups.items())}

    def crossing(key):
        return next((n for n, r in rows.items() if r[key] < r["cpu"]), None)

    return dict(model=model, setup_ns=int(setup), peak_buffer_bytes=int(buffers),
                free_before=int(free0), free_after=int(free1), total_bytes=int(total),
                first_checked_ns=groups[count][0][-1], native_batch=count,
                first_faster_unchecked=crossing("unchecked"),
                first_faster_checked=crossing("checked"), median_ns=rows)


def summarize(data):
    if set(data["cases"]) != {"default", "icache"}:
        raise ValueError("expected both Ibex tops")
    summary = dict(gpu=data["gpu"], compiler=data["compiler"], cli=data["cli"])
    for name, case in data["cases"].items():
        with gzip.open(HERE.parent / f"r69/{name}.json.gz") as f:
            hashes = json.load(f)["samples"][0]["hashes"]
        if (case["hashes"] != hashes or not 0 < case["cut_ns"] < case["wall_ns"]
                or len(case["native_cut_ns"]) != 7 or min(case["native_cut_ns"]) <= 0
                or not 0 < case["widest_and_level"] <= case["widest_cut_level"] <= case["merges"]
                or not 0 < case["levels"] <= case["ands"] < case["nodes"]):
            raise ValueError(f"invalid verified trace for {name}")
        share = case["cut_ns"]/case["wall_ns"]
        summary[name] = dict(**case, cut_share=share, max_speedup=1/(1-share),
                             batch=batches(data[name], case["merges"]))
    summary["exhaustive"] = batches(data["exhaustive"], len(exhaustive())//4)
    return summary


if __name__ == "__main__":
    with gzip.open(sys.argv[1]) as stream:
        print(json.dumps(summarize(json.load(stream)), indent=2))
