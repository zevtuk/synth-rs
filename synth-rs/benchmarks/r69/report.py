"""Replay R69 plain measurements and traced proof controls without CAD tools."""
import argparse
import gzip
import itertools
import json
from pathlib import Path
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from spans import analyze, parse

MODES = ("original", "serial", "parallel")


def spread(items):
    data = list(items)
    return [round(x, 6) for x in (min(data), median(data), max(data))]


def profile(sample):
    spans = parse(sample["trace"])
    dag = analyze(spans, sample["wall_ns"])
    counters = dag["counters"]
    sat_s = counters.pop("sat_ns") / 1e9
    # Account for proof time inclusively, including parallel preparation,
    # without adding overlapping worker and caller intervals.
    inside = set()
    lifts = []
    for s in spans:
        if s.parent in inside:
            inside.add(s.id)
        elif s.name == "proof.lift":
            inside.add(s.id)
            lifts.append(s)
    workers = [s for s in spans if s.id in inside and s.name == "worker"]
    batches = [b for b in dag["batches"] if b["span"] in inside]
    widths = [len(b["workers"]) for b in batches]
    hits = sum(s.size for s in spans if s.name == "lift.recipe_hits")
    lift_hits = sum(s.hits for s in spans if s.id in inside)
    if (hits > lift_hits or max(widths, default=1) > 4 or
            (workers and sample["mode"] != "parallel") or (hits and sample["mode"] == "original")):
        raise ValueError("inconsistent lift counters or scheduling")
    return dict(proof=counters, sat_s=round(sat_s, 6), recipe_hits=hits,
                lift_hits=lift_hits, lift_s=round(sum(s.duration for s in lifts)/1e9, 6),
                lift_partitions=sum(s.partitions for s in spans if s.id in inside),
                peak_lanes=max(widths, default=1), parallel_batches=len(batches),
                worker_s=round(sum(s.duration for s in workers)/1e9, 6),
                join_s=round(sum(b["join_ns"] for b in batches)/1e9, 6),
                finish_gap_s=round(sum(sum(b["finish_gap_ns"]) for b in batches)/1e9, 6))


def summarize(case, baseline, name, library):
    expected = baseline["samples"]["0-1-plain"]["hashes"]
    inputs = case["inputs"].copy()
    ibex = name in ("default", "icache")
    if not ibex:
        inputs["../cells.lib"] = library
    if (inputs != baseline["inputs"]["files"] or case["command"] != baseline["inputs"]["scripts"]["1"]):
        raise ValueError(f"changed workload {name}")
    records = case["samples"]
    wanted = [(i, key) for i, order in enumerate(itertools.permutations(MODES)) for key in order]
    if [(s["round"], s["mode"]) for s in records] != wanted:
        raise ValueError("missing or reordered comparison")
    for s in records:
        if (s["hashes"] != expected or bool(s["trace"]) != (s["round"] == 0)
                or min(s["wall_ns"], s["rss_kib"]) <= 0):
            raise ValueError("changed output, proof report or invalid sample")
    rows = {}
    measured = {}
    for key in MODES:
        warm, *runs = [s for s in records if s["mode"] == key]
        measured[key] = runs
        rows[key] = dict(warmup=profile(warm), wall_s=spread(s["wall_ns"]/1e9 for s in runs),
                         cpu_s=spread(s["user_s"]+s["system_s"] for s in runs),
                         peak_mib=spread(s["rss_kib"]/1024 for s in runs))
    for key in MODES:
        warmup = rows[key]["warmup"]
        for field in ("proof", "lift_partitions", "lift_hits"):
            if warmup[field] != rows["original"]["warmup"][field]:
                raise ValueError(f"proof work changed for {name} {key} {field}")
    a, b = (rows[key]["warmup"] for key in ("serial", "parallel"))
    if (a["recipe_hits"] != b["recipe_hits"] or bool(b["parallel_batches"]) != ibex
            or bool(b["recipe_hits"]) != ibex):
        raise ValueError(f"unexpected preparation path for {name}")

    def speedup(before, after):
        return spread(x["wall_ns"]/y["wall_ns"] for x,y in zip(measured[before], measured[after]))

    return dict(variants=rows, hashes=expected, serial_speedup=speedup("original", "serial"),
                parallel_speedup=speedup("original", "parallel"),
                parallel_over_serial=speedup("serial", "parallel"))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory", type=Path)
    folder = p.parse_args().directory
    host = json.loads((folder / "host.json").read_text())
    if (host["original"] == host["optimized"] or host["flags"] !=
            dict(original=[], serial=[], parallel=["--proof-jobs", "4", "--memory-mib", "64"])):
        raise ValueError("invalid executable comparison")
    with gzip.open(HERE.parent / "r66/samples.json.gz") as f:
        baseline = json.load(f)["cases"]
    result = {}
    for name in ("add-32", "alu-32", "add-128", "alu-128", "default", "icache"):
        with gzip.open(folder / (name + ".json.gz")) as f:
            result[name] = summarize(json.load(f), baseline[name], name, host["library"])
    audits = json.loads((folder / "queries.json").read_text())
    for name in ("default", "icache"):
        for mode in MODES:
            row = audits[name][mode]
            queries = result[name]["variants"][mode]["warmup"]["proof"]["queries"]
            if (row != audits[name]["original"] or row["queries"] != queries
                    or len(bytes.fromhex(row["ordered_sha256"])) != 32):
                raise ValueError("inconsistent per-query audit")
    print(json.dumps(dict(cases=result, spread=["min", "median", "max"]), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
