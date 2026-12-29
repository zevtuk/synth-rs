"""Run from the Cargo workspace after a release build with slang enabled."""
import argparse
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

import program
from targets import BASE, HERE, ROOT, TARGETS, build

CLI = ROOT / "target/release/synth-rs"
REGRESSIONS = {
    "accumulator": (HERE.parent / "r0", HERE.parent / "r0"),
    "ordering": (HERE.parent / "r0", HERE.parent / "r0"),
    "bank": (ROOT / "crates/elaborate/tests/fixtures", ROOT / "examples"),
}


def run(work, cmd, error=None):
    result = subprocess.run(cmd, cwd=work, capture_output=True, text=True, timeout=900)
    if error is not None:
        if result.returncode != 1 or error not in result.stderr or "no compatible" not in result.stderr:
            raise ValueError((cmd, result.stderr))
    elif result.returncode:
        raise RuntimeError((cmd, result.stdout[-1000:], result.stderr[-1500:]))
    return result.stdout


def simulate(work, top, bench, files, marker):
    run(work, ["iverilog", "-g2012", "-gstrict-expr-width", "-s", top,
               "-o", "sim", *files, bench])
    lines = run(work, ["vvp", "-N", "sim"]).splitlines()
    hits = [line for line in lines if line.startswith(marker)]
    if len(hits) != 1:
        raise ValueError(lines)
    return hits[0]


def registers(work):
    for top, (folder, benches) in REGRESSIONS.items():
        source, bench = folder / f"{top}.sv", benches / f"tb_{top}.sv"
        expected = simulate(work, "tb_"+top, bench, [source], "PASS: "+top)
        for frontend in ["native", "slang"]:
            body = (f"read_verilog {source}; synth -frontend {frontend} -top {top}; "
                    "bitblast; aig; techmap")
            run(work, [CLI, "-p", f"read_liberty {BASE}/educational.lib; {body}"], "E_MAP: DFF")
            for target in TARGETS:
                log = run(work, [CLI, "-p", f"read_liberty {target}.lib; {body}; stat; "
                                 "equiv; write_verilog mapped.sv"])
                if "active mapped proof Equivalent (UNSAT)" not in log:
                    raise ValueError(log)
                actual = simulate(work, "tb_"+top, bench, ["mapped.sv", target+".v"], "PASS: "+top)
                if actual != expected:
                    raise ValueError((actual, expected))
                print("PASS", frontend, target, top, "mapped UNSAT", flush=True)


def processor(work, target, k):
    cycles = program.write(work / "trace.txt")
    if cycles != 284:
        raise ValueError(f"unexpected program length {cycles}")
    expected = "PASS rv32 284 cycles 277 retired"
    source = HERE / "rv32.sv"
    # Compact with four-input cuts exceeds both default decision and
    # learned-literal limits in the cover proof.
    limits = ["sat_limits 4000000 200000 8000000"] if k == 4 and target == "compact" else []
    script = "; ".join([*limits, f"read_liberty {target}.lib",
                        f"read_verilog {source}", "synth -frontend slang -top rv32",
                        "write_verilog word.sv", "bitblast", "write_verilog bit.sv",
                        "aig", f"techmap {k}", "stat", "write_verilog mapped.sv"])
    log = run(work, [CLI, "-p", script])
    if not re.search(rf"^cover: .* k {k} .*proof Equivalent \(UNSAT\)", log, re.M):
        raise ValueError(log)
    for stage in ("bitblast", "aig", "techmap"):
        if not re.search(rf"^{stage}: .*registers 1024 .*proof Equivalent \(UNSAT\)", log, re.M):
            raise ValueError(log)
    for files in ([source], ["word.sv"], ["bit.sv"], ["mapped.sv", target+".v"]):
        actual = simulate(work, "tb", HERE / "tb.sv", files, "PASS rv32")
        if actual != expected:
            raise ValueError((files, actual, expected))
    print(expected, target, "source word bit mapped", flush=True)
    print(log, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("case", choices=["registers", *TARGETS, "all"], nargs="?", default="all")
    parser.add_argument("--cut-size", type=int, choices=(2, 4), default=2)
    args = parser.parse_args()
    case = args.case
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        build(work)
        if case in ("registers", "all"):
            registers(work)
        for target in TARGETS:
            if case in (target, "all"):
                processor(work, target, args.cut_size)
