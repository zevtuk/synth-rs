"""Score frozen R67 predictions and physical STA rankings against R79 endpoints."""
import argparse
import gzip
import json
import math
from statistics import mean
import sys

from collect import GROUPS, check
from measure import HERE, TOPS, MODES, CORNERS, STAGES, baseline, r65

sys.path.insert(0, str(HERE.parent/"r67"))
from score import predictions, endpoint


def rank_error(predicted, reference):
    check(len(reference) == 20 and len(set(reference)) == 20, "invalid reference")
    rank = {key: i for i, key in enumerate(predicted, 1)}
    check(len(rank) == len(predicted), "duplicate candidate")
    matches = [rank.get(pin) for pin in reference]
    errors = [abs(i-r) for i, r in enumerate(matches, 1) if r is not None]
    return dict(hits=sum(r is not None and r <= 20 for r in matches),
                unmatched=20-len(errors), mae=round(mean(errors), 2) if errors else None,
                worst_rank=matches[0])


def audit(top, row, ref, stages, *, compare_r67=True):
    if "routed" in stages:
        check(row["signal_routed"] and row["iterations"][-1] == row["drc"], "routing incomplete")
        check(row["extracted"]["nets"] > 0, "no extracted nets")
    views = row["views"]
    check(set(views) == {f"{c}/{m}/{s}" for c in CORNERS for m in MODES for s in stages},
          "missing analysis view")
    gated, widths = r65.CONFIGS[top]
    arcs = {"recovery", "removal"}
    for kind in ("setup", "hold"):
        arcs.update(f"{name}_{kind}" for name in ("root", "gated", "latch"))
        arcs.update(f"bank{i}_{role}_{kind}" for i in range(len(widths)) for role in r65.ROLES)
    stage_ids, corners = {}, {}
    for key, view in views.items():
        corner, mode, stage = key.split("/")
        check(view["gated"] == gated and view["root_including_generated"] == gated+4+len(widths),
              "wrong clock coverage")
        check(set(view["slack"]) == arcs and all(map(math.isfinite, view["slack"].values())),
              "missing slack")
        check(view["libraries"] == corners.setdefault(corner, view["libraries"]), "corner changed")
        check(len(view["libraries"]) == (3 if widths else 1) and
              all("_"+corner+"_" in name for name in view["libraries"]), "mixed corner")
        if corner == "typ":
            check(view["libraries"] == ref["libraries"], "different typical library")
        identity = view["netlist"], view["annotation"]
        check(identity == stage_ids.setdefault(stage, identity), "changed physical inputs")
        if stage == "flat":
            check(identity == (ref["flat"], None), "wrong R67 assembly")
        else:
            check(view["annotation"] and view["annotation"]["spef"], "missing SPEF")
            graph = row["connectivity"][view["netlist"]]
            check(graph["original"] > 0 and (stage == "placed") == (graph["buffers"] == 0),
                  "unexpected clock buffers")
        check(set(view["groups"]) == set(GROUPS), "missing clock group")
        for g, paths in view["groups"].items():
            check(len(paths) >= 20 and len({p for p, _ in paths}) == len(paths), "duplicate or short group")
            slacks = [v for _, v in paths]
            # Preserve OpenSTA tie ordering. End reports can invert sub-ps differences.
            check(all(a <= b + .001 for a, b in zip(slacks, slacks[1:])) and all(map(math.isfinite, slacks)), "invalid endpoint order")
            metric = g.replace("_max", "_setup").replace("_min", "_hold")
            check(abs(view["slack"][metric]-slacks[0]) < .001, "worst slack mismatch")
            if compare_r67 and key == "typ/open/flat":
                check([p for p, _ in paths[:20]] == [r["endpoint"] for r in ref["groups"][g]],
                      "R67 baseline order changed")


def score_top(top, row, stages=STAGES):
    case = baseline(top)
    audit(top, row, case["reference"], stages)
    scores, ff = predictions(case["reports"])
    early = {}
    for group in GROUPS:
        clock, kind = group.split("_")
        setup = kind == "max"
        early[group] = {}
        for stage in ("word", "bit", "aig"):
            values = scores[stage, "weighted", clock, "setup" if setup else "hold"]
            early[group][stage] = sorted(values, key=lambda k: ((-1 if setup else 1)*values[k], k))
    output = {}
    for name, view in row["views"].items():
        corner, mode, stage = name.split("/")
        groups = {}
        for group, paths in view["groups"].items():
            # A physical-only pin (e.g. derived SRAM REN) has no unique RTL
            # endpoint. Keep it in the denominator without inventing an alias.
            ids = [endpoint(p, ff) or "unmapped:"+p for p, _ in paths[:20]]
            metrics = {k: rank_error(v, ids) for k, v in early[group].items()}
            for prior in stages[:stages.index(stage)]:
                previous = row["views"][f"{corner}/{mode}/{prior}"]["groups"][group]
                metrics[prior] = rank_error([p for p, _ in previous], [p for p, _ in paths[:20]])
            groups[group] = metrics
        output[name] = groups
    return output


def render(data, stages=STAGES):
    lines = ["# R79 timing and endpoint correlation", "",
             "Rank cells give top-20 hits and mean absolute rank error among matches. Totals are out of 80 and individual groups out of 20. "
             "The four groups each contribute 20 distinct pins. Missing identities count as misses. "
             "All slack values are in ns. See [methods and limitations](README.md).", ""]
    for top in TOPS:
        row = data[top]
        scores = score_top(top, row, stages)
        lines.extend([f"## {top}", "",
                      f"OpenRCX extracted {row['extracted']['nets']:,} nets. "
                      f"OpenROAD reported {row['drc']:,} final routing violations. "
                      f"Missing driver annotation affected {sum(bool(v['missing_on_paths']) for v in row['views'].values())} views on the top paths.", "",
                      "| Corner / mode / stage | Root setup | Root hold | Gated setup | Gated hold | Recovery | Removal | Slew / cap violations | Unannotated / partial | Word | Bit | AIG |",
                      "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"])

        def metric(groups, model):
            vals = [group[model] for group in groups.values()]
            count = sum(20-v["unmatched"] for v in vals)
            check(count > 0, "no matched endpoints")
            err = sum((v["mae"] or 0)*(20-v["unmatched"]) for v in vals)/count
            missing = f" ({80-count} missing)" if count < 80 else ""
            return f"{sum(v['hits'] for v in vals)} / {err:.1f}{missing}"

        for name, groups in scores.items():
            view = row["views"][name]
            ann, v = view["annotation"], view["violations"]
            cells = [name] + [f"{view['slack'][k]:.3f}" for k in
                               ("root_setup", "root_hold", "gated_setup", "gated_hold", "recovery", "removal")]
            cells.extend([f"{v['slew']} / {v['cap']}",
                          f"{ann['unannotated']} / {ann['partial']}" if ann else "—"])
            cells.extend(metric(groups, s) for s in ("word", "bit", "aig"))
            lines.append("| "+" | ".join(cells)+" |")
        lines.extend(["", "### Earlier STA rankings against "+stages[-1]+" endpoints", "",
                      "| View | Pin load | Placed | CTS | Global route |", "|---|---:|---:|---:|---:|"])
        for c in CORNERS:
            for m in MODES:
                groups = scores[f"{c}/{m}/{stages[-1]}"]
                lines.append("| "+c+"/"+m+" | "+" | ".join(metric(groups,s) for s in stages[:-1])+" |")
        lines.extend(["", "### Routed bit-level predictions by group", "",
                      "| View | Root setup | Root hold | Gated setup | Gated hold |",
                      "|---|---:|---:|---:|---:|"])
        for c in CORNERS:
            for m in MODES:
                group = scores[f"{c}/{m}/routed"]
                cells = [f"{group[g]['bit']['hits']} / {group[g]['bit']['mae']}" for g in GROUPS]
                lines.append("| "+c+"/"+m+" | "+" | ".join(cells)+" |")
        lines.append("")
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--detail", action="store_true")
    parser.add_argument("--input", default=HERE/"observations.json.gz")
    args = parser.parse_args()
    with gzip.open(args.input) as f:
        data = json.load(f)
    if args.detail:
        print(json.dumps({t: score_top(t, data[t]) for t in TOPS}, indent=2))
    else:
        print(render(data), end="")
