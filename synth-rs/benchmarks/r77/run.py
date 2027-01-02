"""Check generated word and mapped behavior and measure the arithmetic control."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/"r75"))
from run import CLI, LIB, inventory, prepare


def simulate(work, design, tb, count):
    subprocess.run(["iverilog", "-g2012", "-s", "tb", "-o", "sim", LIB.with_suffix(".v"),
                    design, HERE/(tb+"_tb.sv")], cwd=work, check=True, timeout=60)
    log = subprocess.check_output(["vvp", "-N", "sim"], cwd=work, text=True, timeout=120)
    if f"PASS {count}" not in log.splitlines():
        raise ValueError(log)


def build(work, front, name, source, repeats):
    pinned = name == "pinned"
    top = "lhs_concat_dynamic" if pinned else "update"
    lib = LIB if pinned else LIB.with_name("timed.lib")
    mapping = ("techmap 2; report_area" if pinned else
               f"techmap 4 -sdc {HERE}/update.sdc -recover-area; report_area; report_timing 1")
    script = (f"read_liberty {lib}; read_verilog {source}; synth -frontend {front} -top {top}; "
              f"write_verilog word.v; bitblast; aig; {mapping}; equiv; write_verilog gates.v")
    work.mkdir()
    samples = []
    previous = None
    for i in range(repeats):
        start = time.perf_counter_ns()
        log = subprocess.check_output([CLI, "-p", script], cwd=work, text=True, timeout=90)
        samples.append(round((time.perf_counter_ns()-start)/1e6, 3))
        (work/f"{i}.log").write_text(log)
        if "equiv: bitblast -> active mapped proof Equivalent (UNSAT)" not in log:
            raise ValueError(log)
        row = dict(area=float(re.search(r"report_area: .* total ([\d.]+)", log)[1]),
                   mapped_sha256=hashlib.sha256((work/"gates.v").read_bytes()).hexdigest())
        if not pinned:
            slack = re.search(r"worst slack ([-\d.]+) ns timed checks 9 unconstrained diagnostics 0", log)
            row["delay_ns"] = round(1-float(slack[1]), 6)
        if previous and previous != row:
            raise ValueError("nonrepeatable mapping")
        previous = row
    tb, count = ("pinned", 262144) if pinned else ("update", 131072)
    for design in ["word.v", "gates.v"]:
        simulate(work, design, tb, count)
    return dict(**row, vectors_per_stage=count, median_ms=statistics.median(samples), samples_ms=samples)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--slang", action="store_true")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    case = next(c for c in inventory() if c["id"] == "lhs_concat_dynamic")
    files, _ = prepare(case, args.out)
    simulate(args.out, HERE/"expanded.sv", "update", 131072)
    baseline = json.loads((HERE/"results.json").read_text()) if args.check else {}
    results = {}
    for front in (["native", "slang"] if args.slang else ["native"]):
        results[front] = {}
        for name in ["expanded", "update", "pinned"]:
            source = (args.out/files[0]).resolve() if name == "pinned" else HERE/(name+".sv")
            row = build(args.out/f"{front}-{name}", front, name, source, 1 if args.check else 5)
            print(front, name, row, flush=True)
            results[front][name] = row
            if args.check:
                for key in row.keys() - {"median_ms", "samples_ms"}:
                    if row[key] != baseline[front][name][key]:
                        raise ValueError(f"changed {front}/{name}/{key}")
    (args.out/"results.json").write_text(json.dumps(results, indent=2)+"\n")


if __name__ == "__main__":
    main()
