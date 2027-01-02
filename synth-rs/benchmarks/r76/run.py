"""Compare explicit child rows and an inferred read-first RAM with identical ports."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
from statistics import median
import subprocess
from time import perf_counter_ns

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIB = ROOT/"examples/techlib/educational"
CLI = ROOT/"target/release/synth-rs"


def source(kind, depth):
    width = depth.bit_length()-1
    path = HERE/"bank.sv" if kind == "bank" else HERE.parent/"r28/dual.sv"
    rtl = path.read_text()
    if depth == 4:
        return rtl
    if kind == "bank":
        rows = "".join(f"    row r{i}(wclk, we && wa == {width}'d{i}, wd, mem[{i}]);\n"
                       for i in range(depth))
        rtl = rtl[:rtl.index("    row r0")] + rows + rtl[rtl.index("    always_ff @(posedge rclk)"):]
    return rtl.replace("[1:0] ra,wa", f"[{width-1}:0] ra,wa").replace("[0:3]", f"[0:{depth-1}]")


def simulate(folder, depth, name, *models):
    args = ["iverilog", "-g2012", "-s", "tb", f"-Ptb.AW={depth.bit_length()-1}",
            "-o", "sim", name, *models, HERE/"tb.sv"]
    subprocess.run(args, cwd=folder, check=True, timeout=60)
    log = subprocess.check_output(["vvp", "-N", "sim"], cwd=folder, text=True, timeout=60)
    if f"PASS {32*depth*depth}" not in log.splitlines():
        raise ValueError((folder, name, log))


def build(folder, front, kind, depth, cli):
    script = [f"read_liberty {LIB}.lib", "read_verilog input.sv",
              f"synth -frontend {front} -top dual", "write_verilog word.sv",
              "bitblast", "write_verilog bit.sv", "aig", "techmap 2",
              "report_area", "equiv", "write_verilog mapped.sv"]
    cmd = ["/usr/bin/time", "-f", "%M", "-o", "rss", cli, "-p", "; ".join(script)]
    start = perf_counter_ns()
    log = subprocess.check_output(cmd, cwd=folder, text=True, timeout=120)
    wall = perf_counter_ns()-start
    (folder/"synth.log").write_text(log)
    ram = f"memory: entries {depth} read-first registers {8*(depth+1)} proof Equivalent (UNSAT)"
    if ((kind == "ram" and ram not in log) or (kind == "bank" and "memory: entries" in log)
            or "active mapped proof Equivalent (UNSAT)" not in log):
        raise ValueError(log)
    match = re.search(r"report_area: library educational instances (\d+) registers (\d+) total ([\d.]+)", log)
    if not match or int(match[2]) != 8*(depth+1):
        raise ValueError(log)
    return dict(wall_ns=wall, rss_kib=int((folder/"rss").read_text()), area=float(match[3]),
                instances=int(match[1]), registers=int(match[2]),
                mapped_sha256=sha256((folder/"mapped.sv").read_bytes()).hexdigest())


def check(folder, front, kind, depth, cli):
    for name in ("input.sv", "word.sv", "bit.sv"):
        simulate(folder, depth, name)
    simulate(folder, depth, "mapped.sv", LIB.with_suffix(".v"))
    script = f"read_verilog input.sv; synth -frontend {front} -top dual; write_verilog -ram macro.sv"
    proc = subprocess.run([cli, "-p", script], cwd=folder, capture_output=True, text=True, timeout=60)
    if kind == "ram" and depth == 4:
        proc.check_returncode()
        simulate(folder, depth, "macro.sv", HERE.parent/"r28/ram4x8.sv")
    elif proc.returncode != 1 or "E_MEMORY" not in proc.stderr or (folder/"macro.sv").exists():
        raise ValueError("unqualified macro export")


def negative(folder, front):
    bank = source("bank", 4)
    mixed = bank.replace("    always_ff @(posedge rclk)",
                         "    always_ff @(posedge wclk) mem[0]<=wd;\n    always_ff @(posedge rclk)")
    alias = bank.replace("wd, mem[1]", "wd, mem[1'b0]")
    ram = source("ram", 4)
    collision = ram.replace("    always_ff @(posedge rclk)",
                            "    always_ff @(posedge rclk) mem[ra]<=wd;\n    always_ff @(posedge rclk)")
    for rtl, code in [(mixed, "E_UNSUPPORTED" if front == "native" else "E_MULTIDRIVER"),
                      (alias, "E_MULTIDRIVER"),
                      (collision, "E_MEMORY" if front == "native" else "E_MULTIDRIVER")]:
        (folder/"bad.sv").write_text(rtl)
        cmd = f"read_verilog bad.sv; synth -frontend {front} -top dual; write_verilog forbidden.sv"
        proc = subprocess.run([CLI, "-p", cmd], cwd=folder, text=True, capture_output=True, timeout=30)
        if (proc.returncode != 1 or code not in proc.stderr
                or (folder/"forbidden.sv").exists()):
            raise ValueError((rtl, proc.stdout, proc.stderr))


def measure(out, fronts, repeats, prior):
    cli = prior.resolve() if prior else CLI
    out.mkdir(parents=True)
    results = {}
    for front in fronts:
        if not prior:
            negative(out, front)
        for depth in (4, 16):
            for i in range(repeats):
                order = ("bank", "ram") if i % 2 else ("ram", "bank")
                for kind in (("bank",) if prior else order):
                    key = f"{front}-{depth}-{kind}"
                    folder = out/key
                    if i == 0:
                        folder.mkdir()
                        (folder/"input.sv").write_text(source(kind, depth))
                    sample = build(folder, front, kind, depth, cli)
                    results.setdefault(key, []).append(sample)
            for kind in (("bank",) if prior else ("ram", "bank")):
                check(out/f"{front}-{depth}-{kind}", front, kind, depth, cli)
            print(f"PASS {front} {depth}x8", flush=True)
    return dict(cli=sha256(cli.read_bytes()).hexdigest(), samples=results)


def summarize(data):
    rows = {}
    for key, samples in data["samples"].items():
        first = samples[0]
        if any(s[k] != first[k] for s in samples for k in
               ("area", "registers", "instances", "mapped_sha256")):
            raise ValueError("unstable mapping "+key)
        rows[key] = dict(area=first["area"], registers=first["registers"],
                         instances=first["instances"],
                         wall_ms=round(median(s["wall_ns"] for s in samples)/1e6, 2),
                         peak_kib=max(s["rss_kib"] for s in samples))
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--slang", action="store_true")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--prior", type=Path, help="measure only the R75 slang bank using this binary")
    args = parser.parse_args()
    if args.prior and (args.check or args.slang):
        parser.error("--prior runs separately")
    fronts = ["slang"] if args.prior else (["native", "slang"] if args.slang else ["native"])
    data = measure(args.out, fronts, 1 if args.check else 5, args.prior)
    (args.out/"results.json").write_text(json.dumps(data, indent=2)+"\n")
    summary = summarize(data)
    if args.check:
        baseline = summarize(json.loads((HERE/"results.json").read_text()))
        for key, row in summary.items():
            if any(row[k] != baseline[key][k] for k in ("area","registers","instances")):
                raise ValueError("mapping changed "+key)
    print(json.dumps(summary, indent=2))
