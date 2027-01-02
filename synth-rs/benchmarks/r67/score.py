"""Rebuild per-clock endpoint recall from R67 records and OpenSTA JSON."""
import argparse
from collections import defaultdict
import gzip
import json
from pathlib import Path
import re
from statistics import median

STAGES = ("word", "bit", "aig")
MODELS = ("depth", "weighted")
GROUPS = {"io": "root", "clk_i:Posedge": "root", "clk_i:Low": "root",
          "__synth_latch0_clk:Posedge": "gated"}


def endpoint(pin, ff):
    """Only documented R64 binding pins. Do not infer state IDs from ranks."""
    match = re.fullmatch(r"__synth_logic\._u(\d+)\.ff/D", pin)
    if match:
        return ff.get(match[1])
    if pin == "__synth_latch0_q_cell_0.hold_en.latch/D":
        return "latch:__synth_latch0_d[0]"
    match = re.fullmatch(r"(__synth_sram\d+)\.ram/A_(ADDR|DIN|MEN|WEN|BM)(\[\d+\])?", pin)
    if match:
        bank, role, index = match.groups()
        suffix = dict(ADDR="addr", DIN="d", MEN="req", WEN="we", BM="mask")[role]
        return f"sram:{bank}_{suffix}{index or '[0]'}"
    if re.fullmatch(r"\w+(\[\d+\])?", pin):
        return "io:" + pin + ("" if pin.endswith("]") else "[0]")
    return None


def predictions(lines):
    scores = defaultdict(dict)
    ff = {}
    ordered = defaultdict(list)
    for line in lines:
        fields = line.rstrip("\n").split("\t")
        if fields[0] in ("R67_INFO", "R67_SKIP"):
            continue
        tag, stage, model, kind, clock, rank, key, score, _, _, _, cell, _ = fields
        if (tag != "R67_V1" or stage not in STAGES or model not in MODELS
                or kind not in ("setup", "hold") or clock not in GROUPS):
            raise ValueError(fields)
        if cell != "-" and ff.setdefault(cell, key) != key:
            raise ValueError(f"conflicting register identity for {cell}")
        values = scores[stage, model, GROUPS[clock], kind]
        if key in values:
            raise ValueError(f"duplicate endpoint {key}")
        values[key] = int(score)
        ordered[stage, model, clock, kind].append((int(rank), int(score), key))
    for (_, _, _, kind), rows in ordered.items():
        sign = -1 if kind == "setup" else 1
        by_score = sorted(rows, key=lambda row: (sign * row[1], row[2]))
        if [r[0] for r in by_score] != list(range(1, len(rows)+1)):
            raise ValueError("recorded ranks disagree with scores")
    if len(set(ff.values())) != len(ff):
        raise ValueError("multiple DFFs for one logical state bit")
    return scores, ff


def compare(checks, clock, kind, scores, ff):
    pins = [c["endpoint"] for c in checks]
    if (len(set(pins)) != 20 or len(pins) != 20
            or any(c["path_group"] != clock or c["target_clock"] != clock or
                   c["path_type"] != kind for c in checks)
            or any(a["slack"] > b["slack"] for a, b in zip(checks, checks[1:]))):
        raise ValueError("expected 20 distinct worst endpoints in slack order")
    ids = [endpoint(pin, ff) for pin in pins]
    known = [key for key in ids if key]
    if len(set(known)) != len(known):
        raise ValueError("ambiguous pin mapping")
    check = "setup" if kind == "max" else "hold"
    result = dict(reference_ids=ids, stages={})
    for stage in STAGES:
        result["stages"][stage] = {}
        for model in MODELS:
            values = scores[stage, model, clock, check]
            if not values:
                raise ValueError(f"missing {stage} {model} {clock} {check}")
            # Merge IO and internal domains according to ibex.sdc before cutting at K.
            sign = -1 if check == "setup" else 1
            order = sorted(values, key=lambda key: (sign * values[key], key))
            ranks = {key: i for i, key in enumerate(order, 1)}
            matched = [ranks.get(key) for key in ids]
            hits = sum(r is not None and r <= 20 for r in matched)
            result["stages"][stage][model] = dict(
                candidates=len(values), hits=hits, recall=hits/len(pins),
                reference_ranks=matched, top20=order[:20],
                unmatched=[p for p, r in zip(pins, matched) if r is None])
    return result


def summarize(case):
    scores, ff = predictions(case["reports"])
    ref = case["reference"]
    groups = {}
    for clock in ("root", "gated"):
        for kind in ("max", "min"):
            key = clock+"_"+kind
            groups[key] = compare(ref["groups"][key], clock, kind, scores, ff)
    control, *samples = case["samples"]
    if (len(samples) != 5 or control["hashes"]["core_mapped.sv"] != ref["mapped"] or
            any(s["hashes"] != control["hashes"] for s in samples)):
        raise ValueError("missing paired runs or different netlist/proof reports")
    for s in samples:
        if not 0 < s["first_ns"] < s["wall_ns"] or any(
                len(s["elapsed_ns"][m]) != 3 or min(s["elapsed_ns"][m]) <= 0 for m in MODELS):
            raise ValueError("invalid timing")
    times = {}
    for model in MODELS:
        first = [s for s in samples if s["first_model"] == model]
        times[model] = dict(
            first_s=round(median(s["first_ns"] for s in first)/1e9, 4),
            first_pct=round(median(100*s["first_ns"]/s["wall_ns"] for s in first), 3),
            stage_ms={stage:round(median(s["elapsed_ns"][model][i] for s in samples)/1e6, 3)
                      for i, stage in enumerate(STAGES)},
            total_ms=round(median(sum(s["elapsed_ns"][model]) for s in samples)/1e6, 3))
    delta = [(sum(s["elapsed_ns"]["weighted"])-sum(s["elapsed_ns"]["depth"]))/1e6 for s in samples]
    hits = {stage: {m: sum(g["stages"][stage][m]["hits"] for g in groups.values())
                    for m in MODELS} for stage in STAGES}
    return dict(groups=groups, timing=times, ranked_registers=len(ff), hits_out_of_80=hits,
                wall_s=round(median(s["wall_ns"] for s in samples)/1e9, 4),
                peak_mib=round(median(s["rss_kib"] for s in samples)/1024, 2),
                paired_extra_ms=[round(t, 3) for t in (min(delta), median(delta), max(delta))])


def compare_selection(calibration, held_out):
    """One model per stage and check, chosen only on the default top."""
    selection = {}
    for stage in STAGES:
        choices = {}
        for key, group in calibration["groups"].items():
            candidates = group["stages"][stage]
            # MODELS puts depth first so a tie keeps the simpler model.
            choices[key] = max(MODELS, key=lambda model: candidates[model]["hits"])

        def hits(case):
            return sum(case["groups"][key]["stages"][stage][model]["hits"]
                       for key, model in choices.items())

        selection[stage] = dict(choices=choices, default_hits=hits(calibration),
                                icache_hits=hits(held_out))
    return selection


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory", type=Path)
    args = p.parse_args()
    result = {}
    for name in ("default", "icache"):
        with gzip.open(args.directory / (name+".json.gz")) as f:
            result[name] = summarize(json.load(f))
    result["selection"] = compare_selection(result["default"], result["icache"])
    print(json.dumps(result, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
