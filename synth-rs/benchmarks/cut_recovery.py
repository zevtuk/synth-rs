"""P14 paired operator sweep against a separately built P13 executable."""
import argparse
import itertools
import json
from pathlib import Path
import re
import subprocess
import tempfile

import run

FLOW = ("read_liberty educational.lib; read_verilog m.sv; synth; bitblast; "
        "aig; techmap 4; stat; equiv")
OPS = "&|^+-"


def measure(folder, binary):
    log = subprocess.run([binary, "-p", FLOW], cwd=folder, capture_output=True,
                         text=True, timeout=30, check=True).stdout
    area = re.findall(r"^techmap: .* area ([.\d]+) proof Equivalent \(UNSAT\)$", log, re.M)
    if len(area) != 1 or not re.search(r"^equiv: .*active mapped proof Equivalent \(UNSAT\)", log, re.M):
        raise ValueError("missing mapped proof")
    return float(area[0])


def sweep(folder, baseline, current):
    (folder / "educational.lib").write_bytes((run.ROOT / "examples/techlib/educational.lib").read_bytes())
    rows = {}
    for width in (4, 8):
        for x, y, z in itertools.product(OPS, repeat=3):
            rtl = (f"module m(input clk,input [{width-1}:0] a,b,output logic [{width-1}:0] q);"
                   f"always_ff @(posedge clk) q<=(q{x}a){y}(a{z}b);endmodule")
            (folder / "m.sv").write_text(rtl)
            rows[f"{width}{x}{y}{z}"] = [measure(folder, cli) for cli in (baseline, current)]
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("baseline", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    report = json.loads(args.report.read_text())
    current = run.ROOT / "target/release/synth-rs"
    if run.digest(current) != report["cli"] or run.digest(run.ROOT / "examples/techlib/educational.lib") != report["educational"]:
        parser.error("suite binary or library mismatch")
    report["baseline_cli"] = run.digest(args.baseline)
    with tempfile.TemporaryDirectory() as directory:
        report["operators"] = sweep(Path(directory), args.baseline.resolve(), current)
    args.report.with_name("cut-recovery.json").write_text(json.dumps(report, indent=2) + "\n")
