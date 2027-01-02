"""Check all work, proof and artifact comparisons and summarize R68 samples offline."""
import argparse
import gzip
import json
from pathlib import Path
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from spans import analyze, parse


def spread(items):
    data = list(items)
    return [round(x, 5) for x in (min(data), median(data), max(data))]


def metrics(sample, width, count):
    spans = parse(sample["trace"])
    dag = analyze(spans, sample["wall_ns"])
    slots, = [s.size for s in spans if s.name == "budget.slots"]
    reservation, = [s.size for s in spans if s.name == "budget.trial_mib"]
    waves = [s.size for s in spans if s.name == "batch"]
    if (reservation <= 0 or not 1 <= slots <= width or
            waves != [min(slots, count-i) for i in range(0, count, slots)] or
            sum(s.name == "candidate.verify" for s in spans) != count or
            len(dag["batches"]) != sum(n > 1 for n in waves)):
        raise ValueError("invalid admission or missing candidate")
    if sample["variant"] == "two_slots" and slots != 2:
        raise ValueError("memory throttling did not admit two workers")
    counters = dag["counters"]
    counters.pop("sat_ns")
    return dict(slots=slots, reservation_mib=reservation, proof=counters,
                join_s=sum(b["join_ns"] for b in dag["batches"])/1e9,
                finish_gap_s=sum(sum(b["finish_gap_ns"]) for b in dag["batches"])/1e9,
                worker_s=sum(sum(b["work_ns"]) for b in dag["batches"])/1e9)


def summarize(case, name, host, baseline):
    count = 4 if name.startswith("alu") else 3
    inputs = baseline["inputs"]
    if dict(case["inputs"], **{"../cells.lib":host["library"]}) != inputs["files"]:
        raise ValueError("different inputs from R66")
    expected = baseline["samples"]["0-1-plain"]["hashes"]
    if baseline["qualification"]["proof"] != "equivalent":
        raise ValueError("missing external qualification")
    variants = {str(n):n for n in host["jobs"]}
    variants.update(fallback=1, two_slots=2)
    samples = {}
    for s in case["samples"]:
        key = s["variant"], s["round"], bool(s["trace"])
        if key in samples or s["hashes"] != expected or min(s["rss_kib"], s["wall_ns"]) <= 0:
            raise ValueError(f"duplicate or inconsistent sample {key}")
        samples[key] = s
    if len(samples) != 11*len(host["jobs"])+2:
        raise ValueError("unexpected sample count")
    result = {}
    proof = reservation = None
    for key, width in variants.items():
        probe = key in ("fallback", "two_slots")
        rounds = range(1, 6) if not probe else [0]
        plain = [samples[key, i, False] for i in rounds] if not probe else []
        traces = [samples[key, i, True] for i in rounds]
        stats = [metrics(s, width, count) for s in traces]
        for m in stats:
            if proof is None:
                proof, reservation = m["proof"], m["reservation_mib"]
            if m["proof"] != proof or m["reservation_mib"] != reservation:
                raise ValueError("proof work or reservation changed")
        jobs = f"-jobs {width}"
        if probe:
            jobs = f"-jobs 4 -memory-mib {1 if key == 'fallback' else 2*reservation}"
        if case["commands"][key] != inputs["scripts"]["1"].replace("-jobs 1", jobs):
            raise ValueError(f"unexpected script for {key}")
        row = dict(slots=spread(m["slots"] for m in stats),
                   join_s=spread(m["join_s"] for m in stats),
                   worker_s=spread(m["worker_s"] for m in stats),
                   finish_gap_s=spread(m["finish_gap_s"] for m in stats))
        runs = traces if probe else plain
        row.update(wall_s=spread(s["wall_ns"]/1e9 for s in runs),
                   cpu_s=spread(s["system_s"]+s["user_s"] for s in runs),
                   peak_mib=spread(s["rss_kib"]/1024 for s in runs))
        if not probe:
            row["warmup_s"] = samples[key, 0, False]["wall_ns"]/1e9
            row["speedup"] = spread(samples["1",i,False]["wall_ns"]/s["wall_ns"]
                                    for i, s in zip(rounds, plain))
        result[key] = row
    return dict(variants=result, proof=proof, reservation_mib=reservation, hashes=expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    folder = parser.parse_args().directory
    host = json.loads((folder / "host.json").read_text())
    if host["jobs"] != sorted({1, 2, 4, host["physical"]}):
        raise ValueError("incomplete CPU comparison")
    with gzip.open(HERE.parent / "r66/samples.json.gz") as f:
        controls = json.load(f)["cases"]
    result = {}
    for name in ("add-32", "alu-32", "add-128", "alu-128"):
        with gzip.open(folder / (name+".json.gz")) as f:
            result[name] = summarize(json.load(f), name, host, controls[name])
    print(json.dumps(dict(cases=result, spread=["min", "median", "max"]), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
