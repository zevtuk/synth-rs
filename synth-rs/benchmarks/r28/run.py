"""Run after building the release CLI. Pass --slang for the optional frontend."""
from pathlib import Path
import argparse
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIB = ROOT / "examples/techlib"
CLI = ROOT / "target/release/synth-rs"
ASSUME = "-assume-domain ca ra high -assume-domain cb rb_n low"


def run(cmd, cwd):
    return subprocess.run(cmd, cwd=cwd, check=True, timeout=120,
                          stdout=subprocess.PIPE, text=True).stdout


def simulate(folder, top, *files):
    run(["iverilog", "-g2012", "-s", "tb", "-o", "sim", *files,
         HERE / f"tb_{top}.sv"], folder)
    if f"PASS {top}" not in run(["vvp", "-N", "sim"], folder).splitlines():
        raise ValueError(files)


def check(folder, frontend, top):
    ram = top == "dual"
    source = HERE / f"{top}.sv"
    flags = "" if ram else ASSUME
    steps = [f"read_liberty {LIB}/educational.lib", f"read_verilog {source}",
             f"synth -frontend {frontend} -top {top} {flags}"]
    if ram:
        steps.append("write_verilog -ram macro.sv")
    steps.extend(["write_verilog word.sv", "bitblast", "write_verilog bit.sv",
                  "aig", "techmap", "equiv", "write_verilog mapped.sv"])
    log = run([CLI, "-p", "; ".join(steps)], folder)
    required = "memory: entries 4 read-first registers 40 proof Equivalent (UNSAT)" if ram else "All state structurally proven equal"
    if required not in log or "active mapped proof Equivalent (UNSAT)" not in log:
        raise ValueError(log)
    simulate(folder, top, source)
    for name in ("word.sv", "bit.sv", "mapped.sv"):
        if not ram and required not in (folder / name).read_text():
            raise ValueError("startup assumption lost")
        simulate(folder, top, name, *([LIB / "educational.v"] if name == "mapped.sv" else []))
    if ram:
        if (folder / "macro.sv").read_text().count("SYNTH_RAM4X8_RF") != 1:
            raise ValueError("expected one macro")
        simulate(folder, top, "macro.sv", HERE / "ram4x8.sv")
    print("PASS", frontend, top, "source word bit mapped", "macro" if ram else "startup")


def reject(folder, script, code):
    result = subprocess.run([CLI, "-p", script], cwd=folder, timeout=120,
                            text=True, capture_output=True)
    if result.returncode != 1 or code not in result.stderr or (folder / "bad.sv").exists():
        raise ValueError((script, result.stderr))


def negative_cases(frontend):
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        large = ROOT / "examples/memory.sv"
        reject(folder, f"read_verilog {large}; synth -frontend {frontend} -top memory; "
               "write_verilog -ram bad.sv", "E_MEMORY")
        reject(folder, f"read_verilog {HERE}/dual.sv; synth -frontend {frontend} -top dual; "
               "bitblast; write_verilog -ram bad.sv", "E_CLI")
        boot = f"read_verilog {HERE}/boot.sv; synth -frontend {frontend} -top boot "
        if frontend == "direct":
            reject(folder, boot + ASSUME, "E_CLI")
        else:
            reject(folder, boot + "-assume-domain ca ra high", "E_RESET")
            reject(folder, boot + ASSUME.replace("rb_n low", "rb_n high"), "E_RESET")
            reject(folder, boot + ASSUME + " -assume-reset ra high", "E_CLI")
        print("PASS", frontend, "negative controls")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--slang", action="store_true")
    args = parser.parse_args()
    for frontend in (["direct", "native", "slang"] if args.slang else ["direct", "native"]):
        negative_cases(frontend)
        for top in (["dual"] if frontend == "direct" else ["dual", "boot"]):
            with tempfile.TemporaryDirectory() as tmp:
                check(Path(tmp), frontend, top)
