"""Fit only on the archived R79 default assembly. Higher scores model more delay."""
import gzip
from hashlib import sha256
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent/"r79"), str(HERE.parent/"r67")]
from report import rank_error
from score import endpoint, predictions, STAGES

GROUPS = ("root_max", "root_min", "gated_max", "gated_min")
WEIGHTS = (1, 2, 4, 8, 16, 32, 64)
# Eighths of an R67 score unit per load, beyond a fixed threshold.
THRESHOLDS = {"fanout": 0, "overload": 75}


def read(path):
    with gzip.open(path) as stream:
        return json.load(stream)


def features(lines):
    scores, ff = predictions(lines)
    peak = {}
    for line in lines:
        if not line.startswith("R67_V1\t"):
            continue
        _, stage, model, kind, clock, _, key, *_, detail = line.split("\t")
        if model == "weighted":
            prefix, value = detail.split(",")[0].split("=")
            if prefix != "peak_loads" or int(value) < 0:
                raise ValueError("invalid peak")
            peak[stage, kind, key] = int(value)
    result = {}
    for (stage, model, clock, kind), values in scores.items():
        if model == "weighted":
            group = clock+("_max" if kind == "setup" else "_min")
            result[stage, group] = {key: (value, peak[stage, kind, key]) for key, value in values.items()}
    return result, ff


def ranking(rows, group, weight=0, threshold=0):
    sign = -1 if group.endswith("_max") else 1
    def order(key):
        score, peak = rows[key]
        return sign*(8*score + weight*max(0, peak-threshold)), key
    return sorted(rows, key=order)


def identities(paths, ff):
    return [endpoint(pin, ff) or "unmapped:"+pin for pin, _ in paths[:20]]


def train():
    inputs = [HERE.parent/"r67/default.json.gz", HERE.parent/"r79/observations.json.gz"]
    rows, ff = features(read(inputs[0])["reports"])
    groups = read(inputs[1])["default"]["views"]["typ/open/routed"]["groups"]
    output = dict(inputs={p.name: sha256(p.read_bytes()).hexdigest() for p in inputs},
                  holdout="pulp-platform/common_cells cc_fifo Depth=8 DataWidth=32",
                  model_sha256=sha256(Path(__file__).read_bytes()).hexdigest(), fits={})
    for name, threshold in THRESHOLDS.items():
        grid = []
        for weight in WEIGHTS:
            metrics = [rank_error(ranking(rows["bit", g], g, weight, threshold),
                                  identities(groups[g], ff)) for g in GROUPS]
            grid.append(dict(weight=weight, hits=sum(m["hits"] for m in metrics),
                             mean_error=sum(m["mae"] for m in metrics)/4))
        best = min(grid, key=lambda r: (-r["hits"], r["mean_error"], r["weight"]))
        output["fits"][name] = dict(weight=best["weight"], threshold=threshold, grid=grid)
    return output


if __name__ == "__main__":
    print(json.dumps(train(), indent=2))
