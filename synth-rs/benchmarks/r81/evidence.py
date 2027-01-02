"""Freeze R81 physical, resource, load and correctness observations."""
from collections import Counter
import gzip
import json
import os
from pathlib import Path
import re
import platform
import shutil
import subprocess
import sys

from build import HERE, R79, TOPS, baseline, digest, reference, validate
from collect import capture
from connectivity import read, require
from distribute import BUF, PREFIX, RESET, plan, morton, select, verify
from measure import STAGES
from report import audit


def library(path):
    costs = {}
    for lib in sorted(path.glob("*_typ_*.lib")):
        for block in re.split(r"\bcell\s*\(", lib.read_text())[1:]:
            name = block.split(")")[0]
            costs[name] = float(re.search(r"\barea\s*:\s*([\d.]+)", block)[1])
    for lib in path.glob("sg13*.lib"):
        text = lib.read_text()
        for strength in (4, 8, 16):
            cell = text.split(f"cell (sg13g2_buf_{strength}) {{")[1].split("\n  }")[0]
            require('function : "A";' in cell and "timing_sense : positive_unate;" in cell,
                    "invalid buffer polarity")
    return costs


def loads(folder, stage, pins):
    work = folder/f"{stage}-typ-open"
    log = subprocess.check_output(["sta", "-no_init", "-exit", HERE/"loads.tcl"], cwd=work,
                                  env=dict(os.environ, DRIVERS=" ".join(pins)),
                                  stderr=subprocess.STDOUT, text=True, timeout=300)
    require("R81_DONE" in log and "Error:" not in log and "Warning:" not in log, "load report")
    result = {}
    for pin, part in zip(pins, log.split("DRIVER ")[1:], strict=True):
        direction = "input port" if pin == RESET else "output"
        require(part.startswith(pin+"\n") and "Number of drivers: 1\n" in part
                and f"Driver pins\n {pin} {direction}" in part, "unexpected driver "+pin)
        result[pin] = dict(loads=int(re.search(r"Number of loads: (\d+)", part)[1]),
                           pf=float(re.search(r"Total capacitance: (?:[\d.]+-)?([\d.]+)\n", part)[1]))
    return result


def check_trial(folder, base):
    validate(base)
    ref = baseline(folder.name)["reference"]
    for name, sha in {"ibex.sdc": ref["sdc"], **ref["libraries"]}.items():
        require(digest(folder/name) == sha, "changed trial constraints/library")
    record = json.loads((folder/"repair.json").read_text())
    require(record["original"] == digest(base/"flat.v")
            and record["candidate"] == digest(folder/"flat.v")
            and record["locations"] == digest(base/"locations.txt"), "changed trial inputs")
    coords = {}
    for line in (base/"locations.txt").read_text().splitlines():
        cell, x, y = line.split()
        coords[cell] = morton(int(x), int(y))
    drivers = select(base/"global-typ-open")
    before = read(base/"flat.v")
    plans = plan(before, drivers, coords)
    verify(before, read(folder/"flat.v"), plans, buffer=BUF)
    for key, (parents, leaves) in plans.items():
        row = record["drivers"][key]
        require(row["load_pf"] == drivers[key] and row["buffers"] == len(parents)
                and row["sinks"] == len(leaves), "changed distribution")


def summarize(folder, row, drivers, trial, stages):
    top = folder.name
    ref = reference(top)
    pins = list(drivers)
    if trial:
        pins += [f"{PREFIX}r70_dist{i}_{n}/X" for i, info in enumerate(drivers.values())
                 for n in range(info["buffers"])]
    row["loads"] = {stage: loads(folder, stage, pins) for stage in ("global", "routed")
                    if stage in stages}
    if "routed" in stages:
        drc = (folder/"drc.rpt").read_text()
        row["drc_types"] = dict(Counter(re.findall(r"^violation type: (.+)$", drc, re.M)))
        row["drc_sha256"] = digest(folder/"drc.rpt")
        require(sum(row["drc_types"].values()) == row["drc"], "incomplete DRC report")
    row["times"] = {}
    for stage in (("place", "route", "routed") if "routed" in stages else ("place",)):
        sec, kib = (folder/(stage+".time")).read_text().split()
        row["times"][stage] = dict(seconds=float(sec), peak_kib=int(kib))
    # Count all physical leaves, including CTS dummy loads and SRAM macros.
    counts = Counter(ref["area"]["cells"])
    if trial:
        counts[BUF] += len(pins)-len(drivers)
    costs = library(folder.parent/"pdk")
    row["flat_cells"] = dict(counts)
    cells = read(folder/f"{stages[-1]}-typ-open"/"design.v")["cells"]
    actual = Counter(c["type"] for c in cells.values())
    require(not counts-actual, "lost original leaves")
    row["physical_cells"] = dict(actual)
    row["unit_area"] = {k: costs[k] for k in sorted(actual)}
    row["sdc"] = digest(folder/"ibex.sdc")
    ref_inputs = dict(baseline(top)["reference"], flat=digest(folder/"flat.v"))
    audit(top, row, ref_inputs, stages, compare_r67=False)
    for view in row["views"].values():
        # Keep all checks, but trim ranked endpoints after validating the complete lists.
        view["groups"] = {k: group[:20] for k, group in view["groups"].items()}


def gather(root, stages=STAGES):
    host = dict(os=platform.freedesktop_os_release()["PRETTY_NAME"], kernel=platform.release(),
                cpu=next(line.split(":")[1].strip() for line in Path("/proc/cpuinfo")
                         .read_text().splitlines() if line.startswith("model name")),
                affinity=sorted(os.sched_getaffinity(0)),
                memory_kib=int(Path("/proc/meminfo").read_text().split()[1]))
    data = dict(pdk=digest(R79/"pdk.json"), tools={}, host=host)
    for cmd, flag in (("sta", "-version"), ("openroad", "-version"), ("yosys", "-V")):
        version = subprocess.check_output([cmd, flag], text=True).strip()
        data["tools"][cmd] = dict(version=version, sha256=digest(Path(shutil.which(cmd))))
    data["inputs"] = {str(p.relative_to(HERE.parent)): digest(p)
                      for p in [*R79.glob("*.tcl"), HERE/"locations.tcl", HERE/"loads.tcl",
                                HERE.parent/"r80/evidence.json.gz"]}
    data["base"] = capture(root/"base", stages, validate_input=validate)
    data["trial"] = capture(root/"trial", stages, validate_input=lambda f: check_trial(f, root/"base"/f.name))
    for top in TOPS:
        folder = root/"trial"/top
        record = json.loads((folder/"repair.json").read_text())
        record["simulation"] = (folder/"simulation.log").read_text().splitlines()
        data["trial"][top]["repair"] = record
        for mode in ("base", "trial"):
            summarize(root/mode/top, data[mode][top], record["drivers"], mode == "trial", stages)
    return data


if __name__ == "__main__":
    result = gather(Path(sys.argv[1]).resolve())
    Path(sys.argv[2]).write_bytes(gzip.compress(json.dumps(result).encode(), mtime=0))
