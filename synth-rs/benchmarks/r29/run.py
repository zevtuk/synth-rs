"""Validate the opt-in settled boundary after building the slang release CLI."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = ROOT / "target/release/synth-rs"
LIB = ROOT / "examples/techlib"
SOURCE = HERE / "settled.sv"
NOTICE = "Settled combinational values only."


def run(work, *args):
    return subprocess.run(args, cwd=work, check=True, timeout=120,
                          text=True, stdout=subprocess.PIPE).stdout


def simulate(work, *files):
    run(work, "iverilog", "-g2012", "-s", "tb", "-o", "sim", *files, HERE / "tb.sv")
    if "PASS settled" not in run(work, "vvp", "-N", "sim").splitlines():
        raise ValueError(files)


def check(work):
    for options, code in [("-frontend slang", "E_UNSUPPORTED"),
                          ("-frontend native -settled", "E_CLI"),
                          ("-frontend slang -settled -settled", "E_CLI")]:
        script = f"read_verilog {SOURCE}; synth {options} -top settled"
        result = subprocess.run([CLI, "-p", script], cwd=work, capture_output=True,
                                text=True, timeout=60)
        if result.returncode != 1 or code not in result.stderr:
            raise ValueError((script, result.stderr))

    script = "; ".join([f"read_liberty {LIB}/educational.lib", f"read_verilog {SOURCE}",
                        "synth -frontend slang -settled -top settled", "write_verilog word.sv",
                        "bitblast", "write_verilog bit.sv", "aig", "write_verilog aig.sv",
                        "techmap", "equiv", "write_verilog mapped.sv"])
    log = run(work, CLI, "-p", script)
    if NOTICE not in log or "active mapped proof Equivalent (UNSAT)" not in log:
        raise ValueError(log)
    simulate(work, "-DTIMED_SOURCE", SOURCE)
    for name in ["word.sv", "bit.sv", "aig.sv", "mapped.sv"]:
        if NOTICE not in (work / name).read_text():
            raise ValueError(f"missing observation contract in {name}")
        simulate(work, name, *([LIB / "educational.v"] if name == "mapped.sv" else []))
    print("PASS settled source word bit AIG mapped, 32 inputs, timing and X/Z controls, mapped UNSAT")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        check(Path(tmp))
