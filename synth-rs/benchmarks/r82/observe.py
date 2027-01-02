"""Measure CTS and routed groups on a single-clock, unrelated FIFO."""
import gzip
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
from time import perf_counter_ns

from physical import HERE, R79, digest, r65
from collect import endpoints
from simulate import simulate
from connectivity import compare, read, require


def timing(work, stage, original):
    folder = work/("sta-"+stage)
    folder.mkdir(exist_ok=True)
    net = work/f"{stage}.v"
    spef = work/f"{stage}.spef"
    graph = read(net, "cc_fifo")
    proof = compare(original, graph)
    require(proof["buffers"] > 0, "missing clock tree")
    lib, = work.glob("sg13*typ*.lib")
    require(lib.read_text() == r65.pin_load_only((work.parent/"pdk"/lib.name).read_text()), "NLDM drift")
    for src, name in [(net, "design.v"), (spef, "design.spef"), (lib, lib.name),
                      (work/"fifo.sdc", "fifo.sdc")]:
        shutil.copyfile(src, folder/name)
    times = []
    for _ in range(3):
        start = perf_counter_ns()
        log = subprocess.check_output(["sta", "-no_init", "-exit", HERE/"timing.tcl"],
                                      cwd=folder, stderr=subprocess.STDOUT, text=True)
        times.append(perf_counter_ns()-start)
        require("R82_DONE" in log and "EDGE root 266\n" in log and
                "Warning:" not in log and "Error:" not in log, log[-1200:])
    require(not (folder/"coverage.rpt").read_text().strip(), "missing constraints")
    pins = set()
    groups = {g: endpoints(folder, g, pins) for g in ("root_max", "root_min")}
    text = (folder/"annotation.rpt").read_text()
    missing = {s.strip() for s in text.splitlines() if s.startswith(" ")}
    counts = list(map(int, re.findall(r"Found (\d+) (?:partially )?unannotated drivers", text)))
    require(len(counts) == 2 and len(missing) == sum(counts) and not missing & pins,
            f"annotation coverage {counts} {sorted(missing & pins)[:5]}")
    return dict(groups=groups, netlist=digest(net), spef=digest(spef), sta=log.splitlines()[0],
                connectivity=proof, library=digest(lib), annotation=counts, wall_ns=times)


def collect(work):
    with gzip.open(work/"early.json.gz") as stream:
        result = json.load(stream)
    require(result["flat"] == digest(work/"flat.v") and
            result["samples"][0]["hashes"]["mapped.sv"] == digest(work/"mapped.sv"), "netlist drift")
    require(digest(work/"fifo.sdc") == digest(HERE/"fifo.sdc"), "SDC drift")
    for name, expected in json.loads((R79/"pdk.json").read_text())["sha256"].items():
        require(digest(work.parent/"pdk"/Path(name).name) == expected, name)
    route = (work/"route.log").read_text()
    coverage = (work/"coverage.log").read_text()
    require(all("R79_DONE" in (work/f"{s}.log").read_text() for s in ("place","route","coverage"))
            and "R79 signal_routed 1" in coverage, "incomplete routing")
    drc = (work/"drc.rpt").read_text().count("violation type:")
    require(drc == int(re.findall(r"Number of violations = (\d+)", route)[-1]), "DRC mismatch")
    result.update(drc=drc, openroad=route.splitlines()[0],
                  extracted=int(re.search(r"Extract (\d+) nets", route)[1]),
                  inputs={str(p.relative_to(HERE.parent)): digest(p) for p in
                          [HERE/"fifo.sdc", HERE/"place.tcl", HERE/"timing.tcl",
                           HERE/"route.tcl", R79/"coverage.tcl", R79/"pdk.json"]})
    for name, expected in result["sources"].items():
        require(digest(work/name) == expected, "FIFO source changed")
    result["simulation"] = simulate(work, ("flat", "cts", "routed"))
    result["inputs"]["r82/tb.sv"] = digest(HERE/"tb.sv")
    result["route_iterations"] = [int(x) for x in re.findall(r"Number of violations = (\d+)", route)]
    original = read(work/"flat.v", "cc_fifo")
    result["views"] = {s: timing(work, s, original) for s in ("cts","routed")}
    return result


if __name__ == "__main__":
    data = collect(Path(sys.argv[1]).resolve())
    Path(sys.argv[2]).write_bytes(gzip.compress(json.dumps(data).encode(), mtime=0))
