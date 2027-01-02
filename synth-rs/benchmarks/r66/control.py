"""Run P5 checks in a separate interpreter because P5 and R31 both import run."""
import json
from pathlib import Path
import re
import sys
from time import perf_counter_ns

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import qor


def main(folder, command):
    times = {}

    def timed(work, stage, *args):
        start = perf_counter_ns()
        result = qor.invoke(work, stage, *args)
        times[stage] = perf_counter_ns() - start
        return result

    family, width = folder.name.split("-")
    start = perf_counter_ns()
    qor.setup_library(folder.parent, folder.parents[2] / "cells.lib")
    inputs, outputs, count = qor.prepare(folder, family, int(width))
    times["prepare"] = perf_counter_ns() - start
    log = timed(folder, "synthesis",
                ["/usr/bin/time", "-o", "peak", "-f", "%M", qor.CLI, "-p", command], 300)
    if "active mapped proof Equivalent (UNSAT)" not in log:
        raise ValueError("missing P5 proof")
    row = dict(flow="auto", peak_kib=int((folder / "peak").read_text()))
    qor.evaluate(folder, row, inputs, outputs, count, invoke_stage=timed)
    timing = timed(folder, "sta", ["sta", "-no_init", "-exit", "sta.tcl"], 30)
    delay = re.search(r"^\s*([\d.]+)\s+data arrival time", timing, re.M)
    if "Warning:" in timing or not delay or float(delay[1]) <= 0 or row["proof"] != "equivalent":
        raise ValueError((row, timing[-1000:]))
    row.update(delay_ns=float(delay[1]), stages_ns=times)
    (folder / "checks.json").write_text(json.dumps(row))


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2])
