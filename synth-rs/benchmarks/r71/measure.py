"""Compare the same verified timing search at different worker counts."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import sys
from time import perf_counter_ns

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = ROOT / "target/release/synth-rs"
sys.path.insert(0, str(HERE.parent))
import qor


def digest(data):
    return hashlib.sha256(data).hexdigest()


def registers(work, width, falling=False):
    lib = (ROOT / "examples/techlib/timed.lib").read_text()
    if falling:
        lib = (lib.replace('clocked_on : "CK"', 'clocked_on : "!CK"')
               .replace("setup_rising", "setup_falling").replace("rising_edge", "falling_edge"))
    (work / "cells.lib").write_text(lib)
    edge = "negedge" if falling else "posedge"
    (work / "rtl.sv").write_text(f"""module dut(input clk, input [{width-1}:0] a,b,c,d, output logic [{width-1}:0] y);
always_ff @({edge} clk) y <= (a & b) ^ (c & d);
endmodule
""")
    (work / "test.sdc").write_text("create_clock -name v -period 1 clk\n" +
        "".join(f"set_input_delay -clock v 0 {pin}\n" for pin in "abcd") +
        "set_output_delay -clock v 0 y\nset_load 0.005 y\n")
    return ("read_liberty cells.lib; read_verilog rtl.sv; synth; bitblast; aig; "
            "techmap 4 -sdc test.sdc -recover-area; report_area; report_timing 1; "
            "equiv; write_verilog mapped.v")


def invoke(work, script, cli, jobs, audit):
    args = f" -jobs {jobs} -memory-mib 512" if jobs else ""
    script = script.replace("-recover-area;", "-recover-area" + args + ";")
    script = script.replace("report_timing 1;", "report_timing 100000;")
    env = os.environ.copy()
    env.pop("SYNTH_RS_CHECK_INCREMENTAL", None)
    if audit:
        env["SYNTH_RS_CHECK_INCREMENTAL"] = "1"
    (work / "mapped.v").unlink(missing_ok=True)
    start = perf_counter_ns()
    proc = subprocess.run(["/usr/bin/time", "-f", "RSS %M", cli, "--profile", "-p", script],
                          cwd=work, env=env, capture_output=True, text=True, timeout=300)
    wall = perf_counter_ns() - start
    if proc.returncode or "active mapped proof Equivalent (UNSAT)" not in proc.stdout:
        raise ValueError(proc.stderr[-1000:] or proc.stdout[-500:])
    text = proc.stdout
    paths = re.findall(r"^path .+$", text, re.M)
    if not paths or len(paths) != int(re.search(r"timed checks (\d+)", text)[1]):
        raise ValueError("incomplete timing report")
    inc = re.search(r"incremental timing: screened (\d+) avoided (\d+)\n", text)
    result = dict(wall_ns=wall, rss_kib=int(re.search(r"RSS (\d+)", proc.stderr)[1]),
                  techmap_ns=int(re.search(r"M10_PASS \d+ techmap (\d+) ok", proc.stderr)[1]),
                  screened=int(inc[1]), avoided=int(inc[2]))
    # Only the screening counters may differ in audit or pre-R71 mode.
    same = dict(stdout=digest(text.replace(inc[0], "").encode()),
                mapped=digest((work / "mapped.v").read_bytes()),
                endpoints=digest("\n".join(paths).encode()), checks=len(paths),
                worst_slack_ns=float(re.search(r"worst slack ([-\d.]+)", text)[1]),
                area=float(re.search(r"total ([\d.]+) library units", text)[1]),
                search=re.search(r"^timing search: .+$", text, re.M)[0])
    return same, result


def measure(work, case, cli, previous, repeats):
    work.mkdir()
    if case in ("rise", "fall"):
        script = registers(work, 256, case == "fall")
    else:
        family, width = case.split("-")
        qor.prepare(work, family, int(width))
        script = qor.carry_flows()["hybrid"][-1]
    reference = None
    lanes = ([0] if previous else []) + [1, 2, 4, 12]
    samples = {str(j): [] for j in lanes}
    for iteration in range(repeats):
        for jobs in (lanes if iteration % 2 == 0 else lanes[::-1]):
            same, result = invoke(work, script, cli if jobs else previous, jobs, False)
            if reference is None:
                reference = same
            if same != reference:
                raise ValueError((case, jobs, reference, same))
            samples[str(jobs)].append(result)
    same, audit = invoke(work, script, cli, 4, True)
    if same != reference or audit["avoided"] or (case != "fall" and not audit["screened"]):
        raise ValueError((case, "audit", same, audit))
    for j in lanes:
        for row in samples[str(j)]:
            if j and (row["screened"] != audit["screened"] or
                      row["avoided"] != samples["1"][0]["avoided"]):
                raise ValueError(f"{case} changed trial counts")
    print(case, {j: round(median(r["wall_ns"] for r in rows)/1e6, 1)
                 for j, rows in samples.items()}, flush=True)
    return dict(reference=reference, samples=samples, audit=audit, script=script,
                rtl=digest((work/"rtl.sv").read_bytes()), sdc=digest((work/"test.sdc").read_bytes()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--cli", type=Path, default=CLI)
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if digest(args.library.read_bytes()) != qor.LIB_HASH or args.repeats < 1:
        parser.error("expected pinned Nangate library and positive repeat count")
    out = args.output.resolve()
    out.mkdir(parents=True)
    shutil.copyfile(args.library, out/"cells.lib")
    results = dict(library=qor.LIB_HASH, cli=digest(args.cli.read_bytes()), cases={})
    if args.previous:
        results["previous"] = digest(args.previous.read_bytes())
    for case in ("rise", "fall", "add-32", "alu-64", "alu-128"):
        results["cases"][case] = measure(out/case, case, args.cli.resolve(),
                                          args.previous and args.previous.resolve(), args.repeats)
        (out/"results.json").write_text(json.dumps(results, indent=2)+"\n")
