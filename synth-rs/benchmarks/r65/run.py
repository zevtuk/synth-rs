"""Time saved R64 Ibex assemblies with the original SG13G2 Liberty tables."""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r64"))
import sg13g2

GATE = "__synth_latch0_q_cell_0.gate"
LATCH = "__synth_latch0_q_cell_0.hold_en.latch"
CONFIGS = {"default": (2154, ()), "icache": (2539, (32, 64, 32, 64))}
ROLES = ("ADDR", "DIN", "MEN", "WEN", "REN", "DOUT")


def check(condition, message):
    if not condition:
        raise ValueError(message)


def pin_load_only(lib):
    # Older OpenSTA selects a wire model by default. Keep all NLDM tables.
    text, count = re.subn(r'^  default_wire_load(?:_selection)? : "[^"]+";\n', '', lib, flags=re.M)
    check(count == 2, "unexpected SG13G2 wire-load defaults")
    return "/* Modified by synth-rs to omit automatic wire-load selection. */\n" + text


def topology(module, gated_count, widths):
    """Verify the SDC clock targets and classify constant endpoints independently."""
    cells = module["cells"]
    root = module["ports"]["clk_i"]["bits"]
    latch, gate = cells[LATCH], cells[GATE]
    hold, driver = latch["connections"], gate["connections"]
    gated = driver["X"]
    check(latch["type"] == "sg13g2_dllrq_1" and gate["type"] == "sg13g2_and2_1"
          and root == driver["A"] == hold["GATE_N"] and hold["Q"] == driver["B"]
          and root != gated and hold["RESET_B"] == ["1"], "clock gate binding changed")
    banks = {f"__synth_sram{i}.ram": f"RM_IHPSG13_1P_256x{w}_c2_bm_bist"
             for i, w in enumerate(widths)}
    flops = Counter()
    constants = {"0": "0", "1": "1"}
    for name, cell in cells.items():
        kind, pins = cell["type"], cell["connections"]
        if kind.startswith("RM_"):
            check(banks.get(name) == kind and pins["A_CLK"] == root and pins["A_BIST_EN"] == ["0"],
                  f"unexpected bank or clock at {name}")
        elif "CLK" in pins:
            flops[tuple(pins["CLK"])] += 1
        elif kind in ("sg13g2_tiehi", "sg13g2_tielo"):
            constants[next(iter(pins.values()))[0]] = "1" if kind.endswith("hi") else "0"
    check(banks.keys() <= cells.keys() and all(cells[n]["type"] == t for n, t in banks.items()),
          "missing SRAM")
    check(flops == {tuple(root): 4, tuple(gated): gated_count}, f"wrong clock loads {flops}")
    # An enabled register with constant select can have a constant D after mux propagation.
    for cell in cells.values():
        if cell["type"] == "sg13g2_mux2_1":
            p = cell["connections"]
            select = constants.get(p["S"][0])
            if select is not None and p["A" + select][0] in constants:
                constants[p["X"][0]] = constants[p["A" + select][0]]
    return constants


def coverage(report, module, constants):
    """Older OpenSTA lists static pins as unconstrained. No blanket exceptions."""
    if not report.strip():
        return 0
    header, *pins = report.strip().splitlines()
    match = re.fullmatch(r"Warning: There are (\d+) unconstrained endpoints\.", header)
    check(match and int(match[1]) == len(pins), report[:500])
    for line in pins:
        endpoint = line.strip()
        instance, _, port = endpoint.rpartition("/")
        pin, _, index = port.partition("[")
        bits = (module["cells"][instance]["connections"][pin] if instance
                else module["ports"][pin]["bits"])
        check(bits[int(index.rstrip("]") or 0)] in constants, f"unconstrained path to {endpoint}")
    return len(pins)


def slack(text, kind, *markers):
    for marker in (f"Path Type: {kind}", *markers):
        check(marker in text, f"missing timing evidence {marker}")
    values = re.findall(r"^\s*(-?\d+\.\d+)\s+slack \((?:MET|VIOLATED)\)", text, re.M)
    check(values, "missing finite path slack")
    return min(map(float, values))


def collect(work, widths, std):
    results = {}
    for kind, test, reset in (("max", "setup", "recovery"), ("min", "hold", "removal")):
        def read(group, *markers):
            text = (work / f"{group}_{kind}.rpt").read_text()
            return slack(text, kind, *markers)

        for clock in ("root", "gated"):
            results[f"{clock}_{test}"] = read(clock, "Path Group: " + clock)
        results[reset] = read("async", f"library {reset} time")
        results["latch_" + test] = read("latch", LATCH + "/D", f"library {test} time")
        for i, width in enumerate(widths):
            bank = f"__synth_sram{i}.ram"
            for role in ROLES:
                evidence = [f"{bank}/A_{role}", f"{bank}/A_CLK", f"RM_IHPSG13_1P_256x{width}_"]
                if role != "DOUT":
                    evidence.append(f"library {test} time")
                results[f"bank{i}_{role}_{test}"] = read(f"{bank}_{role}", *evidence)
    text = (work / "gated_max.rpt").read_text()
    samples = re.findall(r"^\s*([\d.]+)\s+([\d.]+)\s+[\d.]+\s+[\d.]+\s+[\^v] "
                         + re.escape(GATE) + r"/X \(sg13g2_and2_1\)", text, re.M)
    check(samples, "missing propagated generated clock")
    gate = std.split("cell (sg13g2_and2_1) {")[1].split("\n  }")[0]
    cap = float(re.search(r"\bmax_capacitance : ([\d.]+);", gate)[1])
    slew = float(re.search(r"default_max_transition : ([\d.]+);", std)[1])
    load = {"cap_pf": max(float(c) for c, _ in samples), "limit_pf": cap,
            "slew_ns": max(float(s) for _, s in samples), "limit_ns": slew}
    return results, load


def analyze(source, work, name, sta, period, *, audit=None, extra_tcl=""):
    gated, widths = CONFIGS[name]
    raw = sg13g2.sources()
    std = "sg13g2_stdcell" + sg13g2.CORNER
    libs = [std] + [f"RM_IHPSG13_1P_256x{w}_c2_bm_bist" + sg13g2.CORNER for w in sorted(set(widths))]
    for lib in libs:
        (work / lib).write_text(pin_load_only(raw[lib]) if lib == std else raw[lib])
    (work / "IHP-LICENSE").write_text(raw["LICENSE"])
    for file in ("flat.v", "LICENSE", "NOTICE", "CREDITS.md"):
        shutil.copyfile(source / file, work / file)
    shutil.copyfile(HERE / "timing.tcl", work / "timing.tcl")
    (work / "ibex.sdc").write_text((HERE / "ibex.sdc").read_text().replace("@PERIOD@", str(period)))
    subprocess.run(["yosys", "-qp", "read_verilog flat.v; write_json net.json"],
                   cwd=work, check=True, timeout=120)
    module = json.loads((work / "net.json").read_text())["modules"]["ibex_top"]
    (work / "net.json").unlink()
    check(Counter(c["type"] for c in module["cells"].values()) ==
          json.loads((source / "area.json").read_text())["cells"], "R64 leaf inventory changed")
    if audit:
        audit(module)  # R70 verifies and contracts buffer trees for the original topology checks.
    constants = topology(module, gated, widths)
    # A masked single-port bank has bit-mask timing arcs. In both Ibex ways
    # these pins must be static for the full-word write configuration.
    for i in range(len(widths)):
        masks = module["cells"][f"__synth_sram{i}.ram"]["connections"]["A_BM"]
        check(all(bit in constants for bit in masks), "dynamic SRAM mask needs timing coverage")
    script = "timing.tcl"
    if extra_tcl:
        script = "extended.tcl"
        (work / script).write_text("source timing.tcl\n" + extra_tcl)
    proc = subprocess.run([sta, "-no_init", "-exit", script], cwd=work,
                          text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180)
    log = proc.stdout
    check(proc.returncode == 0 and not re.search(r"^(Error|Warning)\b", log, re.M)
          and f"R65 gated {gated}\n" in log and f"R65 SRAMs {len(widths)}\n" in log
          and "R65 complete" in log, f"OpenSTA failed\n{log[-1800:]}")
    (work / "sta.log").write_text(log)
    static = coverage((work / "coverage.rpt").read_text(), module, constants)
    paths, load = collect(work, widths, raw[std])
    negative = sorted(k for k, value in paths.items() if value < 0)
    electrical = [k for k, units in (("cap", "pf"), ("slew", "ns"))
                  if load[f"{k}_{units}"] > load[f"limit_{units}"]]
    summary = dict(configuration=name, period_ns=period, sta=log.splitlines()[0],
                   wire_load="pin_only", negative_slack_reports=negative, gate_violations=electrical,
                   netlist_sha256=hashlib.sha256((work / "flat.v").read_bytes()).hexdigest(),
                   pdk_sha256=sg13g2.SHA256, gated_flops=gated, static_warnings=static,
                   gate=load, slack_ns=paths)
    (work / "summary.json").write_text(json.dumps(summary, indent=2, sort_keys=True)+"\n")
    print(name, f"{period:g} ns", f"{len(negative)}/{len(paths)} negative reports", "slack (ns)",
          {k: v for k, v in paths.items() if not k.startswith("bank")}, "gate", load)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, default=Path("build/r64"))
    parser.add_argument("--out", type=Path, default=Path("build/r65"))
    parser.add_argument("--sta", default="sta")
    parser.add_argument("--period", type=float, default=20.0, help="clock period in ns")
    parser.add_argument("--top-config", choices=CONFIGS, action="append")
    args = parser.parse_args()
    if not math.isfinite(args.period) or args.period <= 0:
        parser.error("period must be finite and positive")
    sta = shutil.which(args.sta)
    if not sta:
        parser.error("OpenSTA executable missing, provide --sta PATH")
    args.out.mkdir(exist_ok=True, parents=True)
    for name in args.top_config or CONFIGS:
        dest = args.out / name
        if dest.exists():
            parser.error(f"output already exists at {dest}")
        with TemporaryDirectory(dir=args.out) as tmp:
            work = Path(tmp)
            analyze(args.input / name, work, name, str(Path(sta).resolve()), args.period)
            work.rename(dest)


if __name__ == "__main__":
    main()
