"""P0: compare emitted combinational netlists under a common evaluator."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
import math
from pathlib import Path
import random
import re
from statistics import median
import subprocess
import time

import run
from characterized import LIB_HASH
from compare import CLI

WIDTHS = (32, 64, 128, 256)
CASES = [(family, w) for family in ("add", "popcount", "shift", "priority", "alu", "mux")
         for w in WIDTHS] + [("mul", w) for w in (8, 16, 32)]
FLOWS = {
    "native": [str(CLI), "-p", "read_liberty -comb ../cells.lib; read_verilog rtl.sv; synth; "
               "bitblast; const_prop; dce; hashing; aig; balance; rewrite; sweep; "
               "techmap 4 -sdc test.sdc -recover-area; report_area; report_timing 1; "
               "equiv; write_verilog mapped.v"],
    "abc": ["yosys", "-p", "read_verilog -sv rtl.sv; synth -top dut -noabc; "
            "abc -liberty ../cells.lib -constr abc.constr -D 1000; clean; "
            "write_verilog -noattr -noexpr mapped.v"],
}
FLOWS["area"] = [*FLOWS["native"][:-1], FLOWS["native"][-1].replace(
    "techmap 4 -sdc test.sdc -recover-area; report_area; report_timing 1;", "techmap 4; report_area;")]
MEASURE = ("read_liberty -lib ../cells.lib; read_verilog mapped.v; hierarchy -check -top dut; "
           "check -assert; tee -o stats.json stat -json -liberty ../cells.lib")
MITER = ("read_verilog -sv rtl.sv; rename dut gold; read_verilog ../models.v mapped.v; "
         "rename dut gate; proc; miter -equiv -flatten gold gate miter; hierarchy -top miter; "
         "opt; check -assert; techmap; opt; aigmap; clean; write_aiger proof.aig")


def design(family, w):
    bits = w.bit_length() - 1
    pair = dict(a=w, b=w)
    ports, width, body = {
        "add": (pair, w, "assign y = a + b;"),
        "mul": (pair, 2*w, "assign y = a * b;"),
        "shift": (dict(a=w, s=bits), w, "assign y = a << s;"),
        "priority": (dict(a=w), bits, f"always_comb begin y=0; for(int i=0;i<{w};i++) if(a[i]) y=i; end"),
        "popcount": (dict(a=w), bits+1, f"always_comb begin y=0; for(int i=0;i<{w};i++) y+=a[i]; end"),
        "alu": (dict(**pair, s=2), w, "assign y = s[1] ? (s[0] ? a ^ b : a & b) : (s[0] ? a - b : a + b);"),
        "mux": (dict(a=w, b=w, h=w, d=w, s=2), w,
                "assign y = s[1] ? (s[0] ? d : h) : (s[0] ? b : a);"),
    }[family]
    inputs = ", ".join(f"input [{n-1}:0] {p}" for p, n in ports.items())
    rtl = f"module dut(input clk, {inputs}, output logic [{width-1}:0] y);\n{body}\nendmodule\n"
    return ports, width, rtl


def prepare(folder, family, w):
    return prepare_rtl(folder, w, *design(family, w))


def prepare_rtl(folder, w, ports, width, rtl, exhaustive=False):
    (folder / "rtl.sv").write_text(rtl)
    (folder / "abc.constr").write_text("set_driving_cell INV_X1\nset_load 5\n")
    sdc = ["create_clock -name v -period 1 [get_ports clk]"]
    for p in ports:
        sdc += [f"set_input_delay -clock v 0 [get_ports {p}]",
                f"set_input_transition 0.05 [get_ports {p}]"]
    sdc.append("set_output_delay -clock v 0 [get_ports y]")
    (folder / "test.sdc").write_text("\n".join(sdc + ["set_load 0.005 y"]) + "\n")
    sta = ["read_liberty ../zero.lib", "read_verilog mapped.v", "link_design dut",
           *[re.sub(r"get_ports ([abhdsy])\]", r"get_ports \1*]", line) for line in sdc],
           "set_load 5 [all_outputs]", "report_checks -path_delay max -digits 9", "exit"]
    (folder / "sta.tcl").write_text("\n".join(sta) + "\n")
    n = sum(ports.values()) + 1
    rng = random.Random(2026 + w)
    patterns = [0, (1 << n)-1] + [1 << i for i in range(n)] + [rng.getrandbits(n) for _ in range(128)]
    if exhaustive:
        patterns = range(1 << n)
    (folder / "vectors").write_text("".join(f"{v:x}\n" for v in patterns))
    (folder / "gold.sv").write_text(rtl.replace("module dut(", "module gold("))
    # Named connections also check vector order and interface preservation.
    bindings = [".clk(x[0])"]
    i = 1
    for pin, size in ports.items():
        bindings.append(f".{pin}(x[{i+size-1}:{i}])")
        i += size
    pins = ", ".join(bindings)
    (folder / "tb.sv").write_text(f"""
module tb;
 reg [{n-1}:0] x, vec [0:{len(patterns)-1}];
 wire [{width-1}:0] a,b;
 gold ref_dut({pins}, .y(a));
 dut gate({pins}, .y(b));
 integer i;
 initial begin
   $readmemh("vectors",vec);
   for(i=0;i<{len(patterns)};i=i+1) begin
     x=vec[i]; #1;
     if((^a === 1'bx) || a !== b) $fatal(1,"mismatch %d",i);
   end
   $display("PASS {len(patterns)}");
 end
endmodule
""")
    return n, width, len(patterns)


class Failure(Exception):
    pass


def invoke(folder, stage, cmd, seconds, row=None):
    cmd = ["timeout", "-k", "2", str(seconds), *cmd]
    if row is not None:
        cmd = ["/usr/bin/time", "-f", "%M", "-o", "peak", *cmd]
    log = folder / (stage + ".log")
    with log.open("wb") as stream:
        start = time.monotonic()
        rc = subprocess.run(cmd, cwd=folder, stdout=stream, stderr=subprocess.STDOUT).returncode
        elapsed = time.monotonic() - start
    if row is not None:
        row.update(synthesis_ms=round(elapsed*1000, 3),
                   peak_rss_kib=int((folder / "peak").read_text().splitlines()[-1]))
    text = log.read_text(errors="replace")
    if rc == 124 or (rc == 137 and elapsed >= seconds):
        raise Failure(stage + "_timeout")
    if rc or re.search(r"^Error[: ]", text, re.M):
        reason = next((s for s in text.splitlines() if s.lower().startswith("error")), f"exit {rc}")
        raise Failure(stage + "_error", reason[:250])
    return text


def evaluate(folder, row, inputs, outputs, count, slang=False, *, invoke_stage=invoke):
    invoke_stage(folder, "measure", ["yosys", "-p", MEASURE], 30)
    stats = json.loads((folder / "stats.json").read_text())["modules"]["\\dut"]
    if (stats["num_port_bits"] != inputs + outputs or stats["sequential_area"] != 0
            or not math.isfinite(stats["area"]) or stats["area"] <= 0
            or any(not re.fullmatch(r"\w+_X\d+", cell) for cell in stats["num_cells_by_type"])):
        raise Failure("invalid_mapping")
    row.update(area=stats["area"], cells=stats["num_cells"])
    invoke_stage(folder, "compile", ["iverilog", "-g2012", "-s", "tb", "-o", "sim",
                                     "gold.sv", "mapped.v", "../models.v", "tb.sv"], 30)
    sim = invoke_stage(folder, "simulation", ["vvp", "-N", "sim"], 30)
    if f"PASS {count}" not in sim.splitlines():
        raise Failure("incomplete_simulation")
    row["vectors"] = count
    try:
        # Align arithmetic decomposition with the ABC frontend. This stops
        # before any ABC call and still starts from the original source RTL.
        miter = MITER
        if row["flow"] == "abc":
            miter = miter.replace("rename dut gold", "synth -top dut -noabc; rename dut gold")
        reader = ["yosys"]
        if slang:
            reader += ["-m", "slang"]
            miter = miter.replace("read_verilog -sv rtl.sv", "read_slang --top dut rtl.sv")
        invoke_stage(folder, "miter", [*reader, "-p", miter], 30)
        with (folder / "proof.aig").open("rb") as f:
            header = f.readline().split()
        if header[0] != b"aig" or list(map(int, header[2:5])) != [inputs, 0, 1]:
            raise Failure("invalid_miter")
        proof = invoke_stage(folder, "cec", ["yosys-abc", "-c", "read_aiger proof.aig; &get; &cec -m"], 15)
        if "not equivalent" in proof.lower():
            raise Failure("cec_mismatch")
        if not re.search(r"^Networks are equivalent\.", proof, re.M):
            raise Failure("cec_unproved")
        row["proof"] = "equivalent"
    except Failure as e:
        row["proof"] = e.args[0]
        if e.args[0] != "cec_timeout":
            raise


def carry_flows():
    native = FLOWS["native"]
    fixed = {name: [*native[:-1], native[-1].replace("bitblast;", f"bitblast -adder {name};")]
             for name in ("ripple", "prefix", "hybrid")}
    auto = [str(CLI), "-p", "read_liberty -comb ../cells.lib; read_verilog rtl.sv; "
            "synth_auto -sdc test.sdc; report_area; report_timing 1; equiv; write_verilog mapped.v"]
    return dict(auto=auto, **fixed, abc=FLOWS["abc"])


def trial(out, sta, family, width, flow, flows=FLOWS, prepare_case=prepare, slang=False,
          synthesis_timeout=None):
    folder = out / f"{family}-{width}-{flow}"
    folder.mkdir()
    inputs, outputs, count = prepare_case(folder, family, width)
    row = dict(family=family, width=width, flow=flow, rtl=run.digest(folder / "rtl.sv"))
    try:
        seconds = synthesis_timeout or (180 if flow == "auto" else 60)
        log = invoke(folder, "synthesis", flows[flow], seconds, row)
        if flow != "abc":
            if "active mapped proof Equivalent (UNSAT)" not in log:
                raise Failure("missing_native_proof")
        if flow in ("prefix", "hybrid", "ripple", "auto"):
            searches = re.findall(r"timing search: k (\d+) trials (\d+)", log)
            recovery = re.findall(r"area recovery: trials (\d+)", log)
            if len(searches) != len(recovery) or not searches:
                raise Failure("missing_search_counts")
            row["searches"] = [dict(k=int(k), timing=int(total)-int(rec), recovery=int(rec))
                               for (k, total), rec in zip(searches, recovery)]
        if flow == "auto":
            selection = re.search(r"^synth_auto: selected .* adder (\w+)$", log, re.M)
            if not selection:
                raise Failure("missing_selection")
            row["selected"] = selection[1]
        if flow not in ("abc", "area"):
            row["truncated"] = "truncated true" in log
            repairs = re.search(r"^load repairs: (\d+)$", log, re.M)
            row["load_repairs"] = int(repairs[1]) if repairs else 0
            arrival = re.search(r"arrival ([\d.]+) required", log)
            if not arrival:
                raise Failure("missing_native_timing")
            row["native_ns"] = float(arrival[1])
        row["mapped"] = run.digest(folder / "mapped.v")
        evaluate(folder, row, inputs, outputs, count, slang)
        timing = invoke(folder, "sta", [sta, "-no_init", "-exit", "sta.tcl"], 30)
        match = re.search(r"^\s*([\d.]+)\s+data arrival time", timing, re.M)
        if not match or "Warning:" in timing or float(match[1]) <= 0:
            raise Failure("invalid_sta")
        delay = float(match[1])
        row.update(delay_ns=delay, adp=round(delay*row["area"], 6),
                   status="ok" if row["proof"] == "equivalent" else "unverified")
    except Failure as e:
        row["status"] = e.args[0]
        if len(e.args) > 1:
            row["reason"] = e.args[1]
    print(folder.name, row["status"], row.get("reason", ""), flush=True)
    return row


METRICS = ("area", "delay_ns", "adp", "synthesis_ms", "peak_rss_kib")


def summarize(rows):
    index, hashes = {}, {}
    for row in rows:
        case = row["family"], row["width"]
        key = (*case, row["flow"])
        if key in index or hashes.setdefault(case, row["rtl"]) != row["rtl"]:
            raise ValueError(f"duplicate case or inconsistent RTL for {key}")
        if row["status"] == "ok":
            if (row["proof"] != "equivalent" or row["vectors"] <= 0 or
                    any(not math.isfinite(row[m]) or row[m] <= 0 for m in METRICS)):
                raise ValueError(f"invalid verified result for {key}")
        index[key] = row
    coverage = {}
    carry = any(r["flow"] == "auto" for r in rows)
    for flow in (carry_flows() if carry else FLOWS):
        group = [r for r in rows if r["flow"] == flow]
        coverage[flow] = dict(status=dict(Counter(r["status"] for r in group)),
                              truncated=sum(bool(r.get("truncated")) for r in group),
                              meets_target=sum(r["status"] == "ok" and r["delay_ns"] <= 1
                                               for r in group))
    comparisons = {}
    comparisons_to_run = (("native", "abc"), ("area", "abc"), ("native", "area"))
    if carry:
        comparisons_to_run = [(a, b) for a in ("prefix", "hybrid", "auto") for b in ("ripple", "abc")]
    for left, right in comparisons_to_run:
        pairs = []
        for case in hashes:
            a, b = index.get((*case, left)), index.get((*case, right))
            if a and b and a["status"] == b["status"] == "ok":
                pairs.append((a, b))
        result = dict(pairs=len(pairs))
        if pairs:
            result["meets_target"] = {left: sum(a["delay_ns"] <= 1 for a, _ in pairs),
                                      right: sum(b["delay_ns"] <= 1 for _, b in pairs)}
            for metric in METRICS:
                ratios = [a[metric]/b[metric] for a, b in pairs]
                result[metric] = dict(median_ratio=round(median(ratios), 6),
                                      wins=sum(x < 1 for x in ratios), ties=ratios.count(1),
                                      losses=sum(x > 1 for x in ratios))
        comparisons[f"{left}/{right}"] = result
    return dict(coverage=coverage, comparisons=comparisons)


def record_selection(row, log):
    # Each carry fixture has one distinct reduction. Preserve the measured
    # options even when the setup requirement rules out every architecture.
    slacks = dict(re.findall(r"adder (\w+) worst setup slack ([-.\d]+) ns", log))
    candidates = re.findall(r"candidate \w+ area ([.\d]+) depth (\d+) feasible (true|false) adder (\w+)", log)
    row["candidates"] = {arch: dict(area=float(area), depth=int(depth), feasible=ok == "true",
                                    slack_ns=float(slacks[arch]))
                         for area, depth, ok, arch in candidates if arch in slacks}
    retry = re.search(r"retry \w+ adder (\w+) k 3 area ([.\d]+) depth (\d+) slack ([-.\d]+) feasible (true|false)", log)
    if retry:
        row["retry"] = dict(adder=retry[1], k=3, area=float(retry[2]), depth=int(retry[3]),
                            slack_ns=float(retry[4]), feasible=retry[5] == "true")
    if row["status"] == "synthesis_error" and "E_MAP: no verified reduction" in log:
        row["status"] = "infeasible"
    if row["status"] in ("ok", "infeasible"):
        options = row["candidates"]
        expected = {"ripple", "prefix", "hybrid"}
        if row["family"] == "alu":
            expected.add("shared")
        if set(options) != expected or len(candidates) != len(expected):
            raise ValueError("missing carry candidate")
        legal = [a for a in options if options[a]["slack_ns"] >= 0]
        winner = min(legal, key=lambda a: (options[a]["area"], options[a]["depth"]), default=None)
        if retry:
            if winner or retry[1] != max(("prefix", "hybrid"), key=lambda a: options[a]["slack_ns"]):
                raise ValueError("unexpected carry retry")
            if row["retry"]["feasible"]:
                winner = retry[1]
        if winner != row.get("selected"):
            raise ValueError("selected architecture disagrees with measured area and timing")


def finish(report, out):
    for row in report["rows"]:
        if row["flow"] == "auto":
            folder = out / f"{row['family']}-{row['width']}-auto"
            record_selection(row, (folder / "synthesis.log").read_text())
    report.update(abc=run.output("yosys-abc", "-c", "version").splitlines()[-1],
                  iverilog=run.output("iverilog", "-V").splitlines()[0],
                  summary=summarize(report["rows"]))
    (out / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")
    print(json.dumps(report["summary"], indent=2))
    if any(r["status"] != "ok" for r in report["rows"]):
        raise SystemExit("Incomplete coverage. See report.json for all results.")


def setup_library(out, liberty):
    (out / "cells.lib").symlink_to(liberty.resolve())
    zero, n = re.subn(r"(?m)^[ \t]*default_wire_load\s*:[^;]+;", "", liberty.read_text())
    if n != 1:
        raise ValueError("expected one default wire model")
    (out / "zero.lib").write_text(zero)
    invoke(out, "models", ["yosys", "-p", "read_liberty -ignore_miss_func -ignore_miss_dir "
                           "-ignore_miss_data_latch cells.lib; write_verilog -noattr models.v"], 30)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("liberty", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--sta", default="sta")
    p.add_argument("--jobs", type=int, default=1)
    p.add_argument("--carry", action="store_true", help="compare carry architectures and timed selection")
    args = p.parse_args()
    flows = carry_flows() if args.carry else FLOWS
    cases = [(f, w) for w in reversed(WIDTHS) for f in ("alu", "add")] if args.carry else CASES
    if "/" in args.sta:
        args.sta = str(Path(args.sta).resolve())
    if run.digest(args.liberty) != LIB_HASH or args.jobs < 1:
        p.error("expected pinned Nangate library and positive job count")
    out = args.output.resolve()
    out.mkdir(parents=True)
    setup_library(out, args.liberty)
    report = dict(liberty=LIB_HASH, jobs=args.jobs, sta=run.output(args.sta, "-version"),
                  yosys=run.output("yosys", "-V"), cli=run.digest(CLI))
    with ThreadPoolExecutor(args.jobs) as pool:
        tasks = [pool.submit(trial, out, args.sta, family, w, flow, flows)
                 for family, w in cases for flow in flows]
        report["rows"] = [task.result() for task in tasks]
    finish(report, out)


if __name__ == "__main__":
    main()
