"""Compare mapped popcounts on the pinned educational library, offline."""
import argparse
import json
import math
from pathlib import Path
import re
import shutil
from statistics import median

import compat
import corpus
import m13
import run

WIDTHS = (32, 64, 128, 256)
CEC = ["yosys-abc", "-c", "read_aiger proof.aig; &get; &cec -m"]
CLI = run.ROOT / "target/release/synth-rs"
YOSYS = ("read_verilog -sv src/cc_popcount.sv; synth -top cc_popcount; "
         "abc -liberty ../educational.lib; clean; write_verilog -noattr -noexpr mapped.v")
MEASURE = ("read_liberty -lib ../educational.lib; read_verilog mapped.v; "
           "hierarchy -check -top cc_popcount; check -assert; "
           "tee -o stats.json stat -json -liberty ../educational.lib; ltp")


def specialize(source, width):
    marker = "InputWidth    = 256,"
    if source.count(marker) != 1 or width not in WIDTHS:
        raise ValueError("unexpected popcount specialization")
    return source.replace(marker, f"InputWidth    = {width},")


def check_proof(log, width, proof=m13.ABC):
    if proof == CEC:
        if not re.search(r"^Networks are equivalent\.", log, re.M):
            raise ValueError("ABC did not prove equivalence")
        return
    shape = rf"i/o =\s+{width}/\s+1\s+lat =\s+0\s+and =\s+0\b"
    if not re.search(shape, log) or not re.search(r"^UNSATISFIABLE\s", log, re.M):
        raise ValueError("missing zero-latch, constant UNSAT miter")


def measurements(folder, width):
    stats = json.loads((folder / "stats.json").read_text())["modules"]["\\cc_popcount"]
    depths = re.findall(r"^Longest topological path in cc_popcount \(length=(\d+)\)",
                        (folder / "measure.log").read_text(), re.M)
    cells = stats["num_cells_by_type"]
    if (len(depths) != 1 or int(depths[0]) < 1 or stats["sequential_area"] != 0
            or stats["num_port_bits"] != width + width.bit_length()
            or not math.isfinite(stats["area"]) or stats["area"] <= 0
            or sum(cells.values()) != stats["num_cells"]):
        raise ValueError(f"invalid mapped measurements in {folder}")
    return dict(area=stats["area"], depth=int(depths[0]), cells=cells,
                instances=stats["num_cells"], xor_xnor=sum(cells.get(k, 0) for k in ("XOR2", "XNOR2")))


def simulate(folder, width, design):
    # Keep the same deterministic M13 count oracle and exercise every weight.
    bench = (run.ROOT / "benchmarks/generated/tb_popcount.sv").read_text()
    bench = bench.replace("255:0", f"{width-1}:0").replace("8:0", f"{width.bit_length()-1}:0")
    bench = bench.replace("256", str(width)).replace("i<8;", f"i<{width//32};")
    (folder / "tb.sv").write_text(bench)
    files = ["src/cc_popcount.sv"] if design == "source" else ["mapped.v", "../educational.v"]
    run.run(folder, design + "-compile.log",
            ["iverilog", "-g2012", "-s", "tb", "-o", "sim", *files, "tb.sv"], 60)
    log = design + ".log"
    run.run(folder, log, ["vvp", "-N", "sim"], 60)
    count = 1 + 3 * width + 1024
    if f"PASS {count}" not in (folder / log).read_text().splitlines():
        raise ValueError(f"incomplete {design} simulation")
    return count


def proof_commands(case):
    formal = m13.formal_command(case)
    # Preserve the M13 proof for synth-rs. For ABC-mapped output, group
    # RTL additions before bit lowering so CEC can match carry cones.
    grouped = [*formal[:-1], formal[-1].replace("rename cc_popcount gold;",
                                               "rename cc_popcount gold; proc; opt; alumacc;")]
    miters = {"synth-rs": formal, "yosys": grouped}
    proofs = {"synth-rs": m13.ABC, "yosys": CEC}
    return miters, proofs


def trial(folder, width, source, cmd, formal, proof):
    (folder / "src").mkdir(parents=True)
    rtl = folder / "src/cc_popcount.sv"
    rtl.write_text(source)
    elapsed = run.run(folder, "synthesis.log", cmd, 180)
    run.run(folder, "measure.log", ["yosys", "-p", MEASURE], 60)
    row = measurements(folder, width)
    if cmd[0] == CLI:
        native = run.metrics((folder / "synthesis.log").read_text(), "cc_popcount")
        if any(native[key] != row[key] for key in ("area", "instances")):
            raise ValueError("native and common evaluator disagree")
        row["internal_proofs"] = native["proofs"]
    return dict(**row, synthesis_ms=elapsed, **verify(folder, width, formal, proof))


def verify(folder, width, formal, proof):
    miter_ms = run.run(folder, "miter.log", formal, 180)
    with (folder / "proof.aig").open("rb") as f:
        header = f.readline().split()
    if len(header) < 6 or header[0] != b"aig" or list(map(int, header[2:5])) != [width, 0, 1]:
        raise ValueError("unexpected AIG miter interface")
    abc_ms = run.run(folder, "abc.log", proof, 180)
    log = (folder / "abc.log").read_text()
    check_proof(log, width, proof)
    simulate(folder, width, "source")
    checks = simulate(folder, width, "mapped")
    return dict(source_sha256=run.digest(folder / "src/cc_popcount.sv"), mapped_sha256=run.digest(folder / "mapped.v"),
                verification_ms=round(miter_ms + abc_ms, 3),
                source_miter="equivalent", checks_per_design=checks)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for report, netlists and logs")
    parser.add_argument("--widths", type=int, nargs="+", choices=WIDTHS, default=WIDTHS)
    parser.add_argument("--repeat", type=int, default=1)
    args = parser.parse_args()
    if args.repeat < 1 or len(set(args.widths)) != len(args.widths):
        parser.error("require positive repeats and distinct widths")
    out = args.output.resolve()
    out.mkdir(parents=True)
    manifest, files = corpus.load()
    case = next(c for c in manifest["cases"] if c["top"] == "cc_popcount")
    source = files[case["project"] + "/" + case["sources"][0]].decode()
    for name in ("educational.lib", "educational.v"):
        shutil.copyfile(run.ROOT / "examples/techlib" / name, out / name)
    commands = {"synth-rs": [CLI, "-p", compat.flow(case)], "yosys": ["yosys", "-p", YOSYS]}
    miters, proofs = proof_commands(case)
    report = dict(revision=run.output("git", "rev-parse", "HEAD"),
                  cli_sha256=run.digest(CLI), yosys=run.output("yosys", "-V"),
                  iverilog=run.output("iverilog", "-V").splitlines()[0],
                  abc=run.output("yosys-abc", "-c", "version"),
                  library_sha256=run.digest(out / "educational.lib"),
                  models_sha256=run.digest(out / "educational.v"),
                  commands=commands, measure=MEASURE, miter=miters, proof=proofs, results=[])
    for width in args.widths:
        rtl = specialize(source, width)
        pair = {}
        for tool, cmd in commands.items():
            trials = [trial(out / f"{width}-{tool}-{i}", width, rtl, cmd, miters[tool], proofs[tool])
                      for i in range(args.repeat)]
            if len({r["mapped_sha256"] for r in trials}) != 1:
                raise ValueError(f"non-reproducible netlist for {tool} at {width}")
            pair[tool] = dict(trials=trials, median_ms=median(r["synthesis_ms"] for r in trials))
            r = trials[0]
            print(width, tool, "area", r["area"], "depth", r["depth"], "XOR/XNOR", r["xor_xnor"],
                  "median ms", pair[tool]["median_ms"], "equivalent", flush=True)
        a = pair["synth-rs"]["trials"][0]
        b = pair["yosys"]["trials"][0]
        if a["source_sha256"] != b["source_sha256"]:
            raise ValueError("different source files")
        report["results"].append(dict(width=width, area_overhead_pct=round(100 * (a["area"] / b["area"] - 1), 2),
                                      **pair))
    (out / "report.json").write_text(json.dumps(report, indent=2, default=str) + "\n")


if __name__ == "__main__":
    main()
