"""Compare frozen rankings to routed pins without changing synthesis decisions."""
from collections import Counter
from hashlib import sha256
import json
import math
from pathlib import Path
import platform
import re
from statistics import median
import sys
from time import perf_counter_ns

from model import HERE, GROUPS, STAGES, features, identities, ranking, rank_error, read, train
from connectivity import require

PIN = "b296e921ef654234fd155db8ddea8cfda3d1c64e7e822219018498165335234a"
DESIGNS = ("default", "icache", "fifo")


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def frozen():
    path = HERE/"model.json"
    params = json.loads(path.read_text())
    require(digest(path) == PIN and params == train(), "changed model or development inputs")
    return {"weighted": (0, 0), **{k: (r["weight"], r["threshold"]) for k, r in params["fits"].items()}}


def check_fifo(data):
    require(data["model"] == PIN and data["drc"] == 0 and data["extracted"] > 0, "unqualified route")
    require(data["simulation"] == dict.fromkeys(("source","flat","cts","routed"), "PASS 1024 cycles")
            and data["route_iterations"][-1] == 0, "simulation or routing check failed")
    manifest = json.loads((HERE.parent/"r25/manifest.json").read_text())
    require(data["sources"] == {n: m["sha256"] for n, m in manifest.items()
                                if m["repository"] == "pulp-platform/common_cells"}, "source drift")
    paths = ("r82/tb.sv", "r82/fifo.sdc", "r82/place.tcl", "r82/timing.tcl", "r82/route.tcl",
             "r79/coverage.tcl", "r79/pdk.json")
    require(data["inputs"] == {n: digest(HERE.parent/n) for n in paths}, "physical input drift")
    control, *runs = data["samples"]
    require("active mapped proof Equivalent (UNSAT)" in data["proof"] and
            sha256(data["proof"].encode()).hexdigest() == control["hashes"]["stdout"]
            and len(runs) == 5 and all(r["hashes"] == control["hashes"] for r in runs),
            "proof or netlist mismatch")
    require(set(data["views"]) == {"cts", "routed"}, "missing physical stage")
    for row in data["views"].values():
        require(row["connectivity"]["buffers"] > 0 and row["annotation"][1] == 0
                and row["library"] == data["views"]["cts"]["library"]
                and len(row["wall_ns"]) == 3 and min(row["wall_ns"]) > 0, "invalid STA")
        require(set(row["groups"]) == set(GROUPS[:2]), "wrong clock groups")
        for paths in row["groups"].values():
            require(len(paths) == len({p for p, _ in paths}) == 304
                    and all(math.isfinite(s) for _, s in paths)
                    and all(a[1] <= b[1]+.001 for a, b in zip(paths, paths[1:])), "bad endpoint order")


def cases():
    archived = read(HERE.parent/"r79/observations.json.gz")
    for name in DESIGNS:
        if name == "fifo":
            early = read(HERE/"fifo.json.gz")
            check_fifo(early)
            views = {"typ/open/"+k: v for k, v in early["views"].items()}
        else:
            early = read(HERE.parent/f"r67/{name}.json.gz")
            views = archived[name]["views"]
            require(views["typ/open/flat"]["netlist"] == early["reference"]["flat"], "Ibex drift")
        yield name, early, views


def metric(order, ids):
    stats = rank_error(order, ids)
    stats["hit_ids"] = [key for key in ids if key in order[:20]]
    known = set(order)
    stats["missing"] = [key for key in ids if key not in known]
    return stats


def score(early, views, models, fifo):
    rows, ff = features(early["reports"])
    if fifo:
        require(len(ff) == 266, "register mapping incomplete")
    results = {}
    for view, routed in views.items():
        if not view.endswith("/routed"):
            continue
        cts = views[view.removesuffix("routed")+"cts"]
        for group, paths in routed["groups"].items():
            # A standalone FIFO has no __synth_logic partition in its flattened names.
            normalized = [(("__synth_logic."+p if fifo and re.fullmatch(r"_u\d+\.ff/D", p) else p), s)
                          for p, s in paths[:20]]
            ids = identities(normalized, ff)
            result = results[view+"/"+group] = {}
            for stage in STAGES:
                for label, params in models.items():
                    order = ranking(rows[stage, group], group, *params)
                    result[stage+"/"+label] = metric(order, ids)
            if fifo:
                # Ensure the complete physical and logical universes match, not just the worst pins.
                pins = {p for p, _ in paths}
                require(pins == {p for p, _ in cts["groups"][group]}, "CTS pin mismatch")
                expected = {f"_u{cell}.ff/D" for cell in ff}
                require(expected <= pins, "DFF identity mismatch")
                values = rows["bit", group]
                require(len(values) == len(paths) and set(ids) <= values.keys(), "unjoined FIFO endpoints")
                counts = Counter(values.values())
                top = Counter(values[key] for key in ids)
                result["bit/weighted"]["ties"] = [
                    dict(score=k[0], peak=k[1], endpoints=counts[k], routed_hits=n)
                    for k, n in top.items()]
            result["cts"] = metric([p for p, _ in cts["groups"][group]], [p for p, _ in paths[:20]])
            old = set(result["bit/weighted"]["hit_ids"])
            for model in models:
                row = result["bit/"+model]
                new = set(row["hit_ids"])
                row.update(recovered=sorted(new-old), lost=sorted(old-new))
    return results


def benchmark(models):
    timings = dict(python=platform.python_version(), cpu=next(s.split(":")[1].strip() for s in
                   Path("/proc/cpuinfo").read_text().splitlines() if s.startswith("model name")), runs={})
    for name, early, _ in cases():
        samples = timings["runs"][name] = []
        for i in range(12):
            start = perf_counter_ns()
            rows, _ = features(early["reports"])
            sample = dict(parse=perf_counter_ns()-start)
            for label in (list(models) if i % 2 else reversed(models)):
                start = perf_counter_ns()
                for (stage, group), candidates in rows.items():
                    ranking(candidates, group, *models[label])
                sample[label] = perf_counter_ns()-start
            if i:
                samples.append(sample)
    return timings


def render(results, times):
    lines = ["# R82 · Routed endpoint prediction", "",
             "Each entry gives hits out of 20 / missing IDs / mean absolute rank error among matches.",
             "The last two columns count recovered and lost bit-level hits relative to weighted bit.",
             "[Methods and decision](README.md)", ""]
    for name, groups in results.items():
        lines += ["## "+name, "", "| View and check | Word | Bit | AIG | Bit + fanout | Bit + overload | CTS | Fanout +/− | Overload +/− |",
                  "|---|---:|---:|---:|---:|---:|---:|---:|---:|"]
        for key, row in groups.items():
            cells = [key.replace("/routed", "").replace("_max"," setup").replace("_min"," hold")]
            for model in ("word/weighted","bit/weighted","aig/weighted","bit/fanout","bit/overload","cts"):
                r = row[model]
                err = "—" if r["mae"] is None else f"{r['mae']:.1f}"
                cells.append(f"{r['hits']} / {r['unmatched']} / {err}")
            for model in ("bit/fanout","bit/overload"):
                cells.append(f"+{len(row[model]['recovered'])} / −{len(row[model]['lost'])}")
            lines.append("| "+" | ".join(cells)+" |")
        lines.append("")
    lines += ["## FIFO bit-level ties", "",
              "Endpoints with the same weighted score and peak load remain tied under both adjustments.", "",
              "| Check | Score | Peak loads | Tied candidates | In routed worst 20 |",
              "|---|---:|---:|---:|---:|"]
    for group, row in results["fifo"].items():
        check = "Setup" if group.endswith("_max") else "Hold"
        for tie in row["bit/weighted"]["ties"]:
            lines.append(f"| {check} | {tie['score']} | {tie['peak']} | {tie['endpoints']} | {tie['routed_hits']} |")
    lines.append("")
    lines += ["## Analysis cost", "", "Median milliseconds. Each sort covers all three stages and both checks.",
              "", "| Design | CLI word | CLI bit | CLI AIG | Parse | Weighted sort | Fanout sort | Overload sort |",
              "|---|---:|---:|---:|---:|---:|---:|---:|"]
    for name, early, _ in cases():
        runs = times["runs"][name]
        require(len(runs) == 11 and all(min(r.values()) > 0 for r in runs), "incomplete timing")
        cli = [r["elapsed_ns"] if name == "fifo" else r["elapsed_ns"]["weighted"]
               for r in early["samples"][1:]]
        require(len(cli) == 5 and all(len(t) == 3 and min(t) > 0 for t in cli), "missing CLI timings")
        values = [median(column) for column in zip(*cli)]
        values.extend(median(r[k] for r in runs) for k in ("parse", "weighted", "fanout", "overload"))
        lines.append(f"| {name} | "+" | ".join(f"{v/1e6:.3f}" for v in values)+" |")
    fifo = read(HERE/"fifo.json.gz")
    lines += ["", "For the FIFO, the median first word report finished "
              f"{median(s['first_ns'] for s in fifo['samples'][1:])/1e6:.3f} ms after script entry. "
              "Median OpenSTA wall times for both checks, including reading the design and parasitics, "
              f"were {median(fifo['views']['cts']['wall_ns'])/1e6:.1f} ms after CTS and "
              f"{median(fifo['views']['routed']['wall_ns'])/1e6:.1f} ms after routing."]
    return "\n".join(lines)+"\n"


if __name__ == "__main__":
    models = frozen()
    if sys.argv[1:] == ["--measure"]:
        print(json.dumps(benchmark(models), indent=2))
    else:
        results = {n: score(e, v, models, n == "fifo") for n, e, v in cases()}
        if sys.argv[1:] == ["--json"]:
            print(json.dumps(results, indent=2))
        else:
            print(render(results, json.loads((HERE/"cost.json").read_text())), end="")
