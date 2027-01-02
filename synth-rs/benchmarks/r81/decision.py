"""Validate all four assemblies offline and decide whether to retain each repair."""
from argparse import ArgumentParser
from collections import Counter
import gzip
import json
import math
from pathlib import Path

from build import HERE, R79, TOPS, baseline, digest, reference
from connectivity import require
from distribute import BUF, LIMIT, PREFIX, RESET
from measure import STAGES
from report import audit

ROUTED = ("typ/open/routed", "typ/functional/routed", "slow/open/routed", "slow/functional/routed")


def area(row, stage):
    return sum(count*row["unit_area"][kind] for kind, count in row[stage+"_cells"].items())


def validate_pair(top, base, trial):
    ref = reference(top)
    record = trial["repair"]
    original = ref["verified"]["flat.v"]
    target = record["candidate"]
    require(record["original"] == original and target != original, "assembly mismatch")
    for stage in ("mapped", "flat"):
        for test in ("directed", "seed=45", "seed=1"):
            require(f"PASS SG13G2 {top} {stage} {test} 768 cycles 464 output bits"
                    in record["simulation"], "incomplete simulation")
    require(record["simulation"][-1] == "Verified "+target, "simulation input mismatch")
    drivers = record["drivers"]
    require(len(drivers) == 5 and RESET in drivers, "missing target")
    count = sum(v["buffers"] for v in drivers.values())
    orig = ref["area"]["instances"]
    require(record["proof"] == dict(original=orig, buffers=count, dummy=0), "buffer proof")
    initial = Counter(ref["area"]["cells"])
    for row, sha in [(base, original), (trial, target)]:
        expected = dict(baseline(top)["reference"], flat=sha)
        require(row["sdc"] == expected["sdc"], "SDC drift")
        audit(top, row, expected, STAGES, compare_r67=False)
        require(row["version"] == base["version"], "tool changed")
        require(sum(row["drc_types"].values()) == row["drc"] and
                all(n > 0 for n in row["drc_types"].values()), "routing violation inventory")
        require(set(row["times"]) == {"place", "route", "routed"} and all(
            r["seconds"] > 0 and r["peak_kib"] > 0 for r in row["times"].values()), "resource sample")
        leaves = initial.copy()
        if row is trial:
            leaves[BUF] += count
        require(row["flat_cells"] == leaves and not leaves-Counter(row["physical_cells"]), "leaf count")
        graph = row["connectivity"][row["views"]["typ/open/routed"]["netlist"]]
        require(graph["original"] == leaves.total() and sum(row["physical_cells"].values()) ==
                sum(graph.values()), "routed inventory")
        require(row["unit_area"].keys() == row["physical_cells"].keys() and
                all(math.isfinite(v) and v > 0 for v in row["unit_area"].values()), "area model")
        require(set(row["loads"]) == {"global", "routed"}, "missing load measurement")
        for view in row["views"].values():
            require(view["sta"] == base["views"]["typ/open/flat"]["sta"], "STA version drift")
            require(set(view["violations"]) == {"cap", "slew"} and
                    min(view["violations"].values()) >= 0, "electrical checks")
    require(abs(area(base, "flat")-float(ref["area"]["area_um2"])) < .00001, "baseline area")
    # CTS can select different output-free dummy loads for each placement.
    for kind in base["unit_area"].keys() & trial["unit_area"].keys():
        require(trial["unit_area"][kind] == base["unit_area"][kind], "different cell areas")
    for stage in ("global", "routed"):
        a, b = base["loads"][stage], trial["loads"][stage]
        require(a.keys() == drivers.keys() and len(b) == count+len(a), "load inventory")
        for i, (pin, spec) in enumerate(drivers.items()):
            require(a[pin]["loads"] == spec["sinks"] > LIMIT and
                    b[pin]["loads"] == spec["root_fanout"], "wrong number of loads")
            if stage == "global":
                require(abs(a[pin]["pf"] - spec["load_pf"]) <= .0051, "stale load ranking")
            branches = [b[f"{PREFIX}r70_dist{i}_{j}/X"]["loads"] for j in range(spec["buffers"])]
            require(sum(branches)+b[pin]["loads"] == spec["sinks"]+len(branches)
                    and max(*branches, b[pin]["loads"]) == spec["max_fanout"] <= LIMIT, "tree fanout")
        require(all(v["loads"] > 0 and 0 < v["pf"] < math.inf
                    for v in [*a.values(), *b.values()]), "invalid load")


def regressions(base, trial):
    """Require no routed slack loss on any arc, even one with positive slack."""
    reasons = []
    if trial["drc"] > base["drc"]:
        reasons.append("routing violations")
    if trial["drc_types"].get("Short", 0):
        reasons.append("router shorts")
    for view in ROUTED:
        old, new = base["views"][view], trial["views"][view]
        if new["missing_on_paths"] or new["annotation"]["partial"]:
            reasons.append(view+" incomplete annotation")
        for key, value in old["slack"].items():
            if new["slack"][key] < value:
                reasons.append(view+" "+key)
        for key, value in old["violations"].items():
            if new["violations"][key] > value:
                reasons.append(view+" "+key)
    for pin, load in base["loads"]["routed"].items():
        if trial["loads"]["routed"][pin]["pf"] >= load["pf"]:
            reasons.append("no load reduction at "+pin)
    return reasons


def decisions(data):
    require(data["pdk"] == digest(R79/"pdk.json"), "PDK changed")
    paths = [*R79.glob("*.tcl"), HERE/"locations.tcl", HERE/"loads.tcl",
             HERE.parent/"r80/evidence.json.gz"]
    require(data["inputs"] == {str(p.relative_to(HERE.parent)): digest(p) for p in paths},
            "changed release inputs")
    tools = data["tools"]
    require(set(tools) == {"sta", "openroad", "yosys"} and
            all(t["version"] and len(t["sha256"]) == 64 for t in tools.values()), "tool pins")
    result = {}
    for top in TOPS:
        base, trial = data["base"][top], data["trial"][top]
        validate_pair(top, base, trial)
        require(base["version"].strip() == "OpenROAD "+tools["openroad"]["version"] and
                base["views"]["typ/open/flat"]["sta"].startswith("OpenSTA "+tools["sta"]["version"]+" "),
                "log and tool versions differ")
        reasons = regressions(base, trial)
        record = trial["repair"]
        result[top] = dict(selected="base" if reasons else "trial", regressions=reasons,
                           flat_sha256=record["original" if reasons else "candidate"])
    return result


def render(data):
    choices = decisions(data)
    lines = ["# R81 · Routed buffer trials", "",
             "Each pair shows original → buffered. [Methods and limitations](README.md).", "",
             f"Measured on {data['host']['cpu']} with {len(data['host']['affinity'])} logical CPUs.",
             " · ".join(f"{k} {v['version']}" for k, v in data["tools"].items()), ""]
    for top, choice in choices.items():
        pair = [data[k][top] for k in ("base", "trial")]
        base, trial = pair
        drivers = trial["repair"]["drivers"]
        action = "Keep original" if choice["selected"] == "base" else "Select trial"
        lines += [f"## {top} · {action}", "",
                  f"Selected flat SHA-256 `{choice['flat_sha256']}`.", "",
                  "| Assembly | Flat µm² | Routed µm² | Place through global s | Route and extract s | Peak MiB | DRC |",
                  "|---|---:|---:|---:|---:|---:|---:|"]
        for name, row in zip(("Original", "Buffered"), pair):
            times = row["times"]
            peak = max(t["peak_kib"] for t in times.values())/1024
            lines.append(f"| {name} | {area(row,'flat'):,.1f} | {area(row,'physical'):,.1f} | "
                         f"{times['place']['seconds']:.2f} | {times['route']['seconds']:.2f} | "
                         f"{peak:.1f} | {row['drc']} |")
        for label, row in zip(("Original", "Buffered"), pair):
            if row["drc"]:
                lines += ["", label+" router findings include "+
                          ", ".join(f"{n} × {kind}" for kind, n in row["drc_types"].items())+"."]
        lines += ["", "### Typical open driver loads", "",
                  "| Driver | Sinks | Buffers | Root fanout | Global pF | Routed pF |",
                  "|---|---:|---:|---:|---:|---:|"]
        for pin, spec in drivers.items():
            pairs = [" → ".join(f"{r['loads'][s][pin]['pf']:.3f}" for r in pair)
                     for s in ("global", "routed")]
            lines.append(f"| `{pin}` | {spec['sinks']} | {spec['buffers']} | {spec['root_fanout']} | "
                         + " | ".join(pairs)+" |")
        branches = [load["pf"] for pin, load in trial["loads"]["routed"].items() if pin not in drivers]
        lines += ["", f"Of {len(branches)} added outputs, {sum(c > .3 for c in branches)} exceed "
                  f"0.30 pF after routing. Maximum load is {max(branches):.3f} pF.", "",
                  "### Regressions at the routed decision point", ""]
        for item in choice["regressions"]:
            if "/" not in item:
                lines.append("- "+item)
        for view in ROUTED:
            checks = [item.split(" ", 1)[1] for item in choice["regressions"] if item.startswith(view+" ")]
            lines.append(f"- {view} has {len(checks)} regressions" +
                         (" including "+", ".join(checks[:6]) if checks else "")+".")
        lines += ["", "### Slack in ns and electrical violation counts", "",
                  "Setup and hold show the worse of root and gated clocks. The decision checks "
                  "each clock, latch and SRAM arc separately.", "",
                  "| View | Setup | Hold | Recovery | Removal | Slew | Cap |",
                  "|---|---:|---:|---:|---:|---:|---:|"]
        for view in base["views"]:
            metrics = []
            for row in pair:
                v = row["views"][view]
                slack = v["slack"]
                values = [min(slack["root_"+k], slack["gated_"+k]) for k in ("setup", "hold")]
                values += [slack["recovery"], slack["removal"]]
                metrics.append([f"{x:.3f}" for x in values]+[str(v["violations"][k]) for k in ("slew", "cap")])
            lines.append("| "+view+" | "+" | ".join(" → ".join(x) for x in zip(*metrics))+" |")
        lines.append("")
    return "\n".join(lines)


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, default=HERE/"observations.json.gz")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    with gzip.open(args.input) as stream:
        evidence = json.load(stream)
    if args.json:
        print(json.dumps(decisions(evidence), indent=2))
    else:
        print(render(evidence), end="")
