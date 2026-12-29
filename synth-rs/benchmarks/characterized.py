"""Remap verified P3 AIGs to Nangate and evaluate the emitted gates with OpenSTA."""
import argparse
import json
import math
from pathlib import Path
import re
import shutil

import crossover
import run

LIB_HASH = "8d540a4d4cf6d09d27c87ad067857a9c0c2eeb023ab7a56e058cd3113db4e9b1"
STA = """read_liberty cells.lib
read_verilog gates.v
link_design graph
create_clock -name v -period 2
set_input_delay -clock v 0 [all_inputs]
set_output_delay -clock v 0 [all_outputs]
set_input_transition 0.05 [all_inputs]
set_load 5 [all_outputs]
report_checks -path_delay max -digits 6
exit
"""


def check(folder, name, cmd):
    crossover.invoke(folder, name, cmd)
    log = (folder / (name + ".log")).read_text()
    if re.search(r"^Error[: ]", log, re.M):
        raise ValueError(f"tool error in {folder}/{name}.log")
    return log


def trial(folder, source, width, signature, lib, sta, script, period):
    folder.mkdir()
    (folder / "cells.lib").symlink_to(lib)
    shutil.copyfile(source / "graph.aig", folder / "graph.aig")
    (folder / "wrapper.v").write_text(crossover.wrapper(width))
    (folder / "sta.tcl").write_text(script)
    log = check(folder, "map", ["yosys-abc", "-c",
        "read_lib cells.lib; read_aiger graph.aig; write_aiger -s imported.aig; "
        "map -a; print_stats; write_verilog gates.v"])
    area = float(re.search(r"area =\s*([\d.]+)", log)[1])
    check(folder, "import", ["yosys", "-p",
        "read_aiger imported.aig; write_aiger -symbols -ascii imported.aag"])
    graph = crossover.graph((folder / "imported.aag").read_text(), width)
    if crossover.signature(*graph, width) != signature:
        raise ValueError(f"input differs from verified P3 graph in {folder}")
    check(folder, "expand", ["yosys", "-p",
        "read_liberty -ignore_miss_func -ignore_miss_dir -ignore_miss_data_latch cells.lib; "
        "read_verilog gates.v wrapper.v; hierarchy -check -top cc_popcount; flatten; "
        "techmap; opt; aigmap; clean; write_aiger -symbols check.aig"])
    proof = check(folder, "cec", ["yosys-abc", "-c", "cec graph.aig check.aig"])
    if not re.search(r"^Networks are equivalent", proof, re.M):
        raise ValueError(f"missing CEC proof in {folder}")
    timing = check(folder, "timing", [sta, "-no_init", "-exit", "sta.tcl"])
    slack = float(re.search(r"^\s*(-?[\d.]+)\s+slack \((?:MET|VIOLATED)\)", timing, re.M)[1])
    return dict(area=area, slack_ns=slack, delay_ns=round(period-slack, 6),
                graph_sha256=signature["sha256"], cec="equivalent")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("p3", type=Path)
    parser.add_argument("liberty", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--sta", default="sta")
    parser.add_argument("--period-ns", type=float, default=2.0)
    args = parser.parse_args()
    period = args.period_ns
    if not math.isfinite(period) or period <= 0:
        parser.error("expected a positive finite clock period")
    script = STA.replace("-period 2", f"-period {period}")
    lib = args.liberty.resolve()
    if run.digest(lib) != LIB_HASH:
        parser.error("expected pinned Nangate library")
    args.output.mkdir(parents=True)
    reference = json.loads(Path(__file__).with_name("reductions-reference.json").read_text())
    report = dict(sta=run.output(args.sta, "-version"), yosys=run.output("yosys", "-V"),
                  abc=run.output("yosys-abc", "-c", "version"), liberty_sha256=LIB_HASH,
                  timing_script=script, results=[], winners={})
    for case in reference["results"]:
        width = case["width"]
        feasible = []
        for mode, row in case["rows"].items():
            name = f"{width}-{mode}"
            result = trial(args.output/name, args.p3/name, width, row["graph"], lib, args.sta, script, period)
            report["results"].append(dict(width=width, mode=mode, **result))
            print(name, result["area"], result["delay_ns"], "ns", flush=True)
            if result["slack_ns"] >= 0:
                feasible.append((result["area"], result["delay_ns"], mode))
        winner = min(feasible)[2] if feasible else None
        report["winners"][width] = winner
        print(width, "minimum feasible area:", winner or "infeasible")
    (args.output/"report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
