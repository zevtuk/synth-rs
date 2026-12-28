"""Simulate the original fixed-array RTL and each emitted implementation."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIB = ROOT / "examples/techlib"


def run(*cmd):
    return subprocess.check_output(cmd, cwd=HERE, text=True, timeout=120)


def check(work):
    word, bits, mapped = [work / name for name in ("word.sv", "bits.sv", "mapped.sv")]
    script = (f"read_liberty {LIB}/educational.lib; read_verilog arrays.sv; "
              f"synth -frontend slang -top arrays; stat; write_verilog {word}; "
              f"bitblast; write_verilog {bits}; aig; techmap; stat; equiv; write_verilog {mapped}")
    log = run(ROOT / "target/release/synth-rs", "-p", script)
    if "active mapped proof Equivalent (UNSAT)" not in log:
        raise RuntimeError(log)
    for line in log.splitlines():
        if line.startswith(("top:", "bitblast:", "techmap:")):
            print(line)
    run("verilator", "--binary", "--timing", "--top-module", "tb", "-Wno-fatal",
        "--Mdir", work / "obj", "arrays.sv", "tb.sv")
    traces = [run(work / "obj/Vtb")]
    for sources in [(word,), (bits,), (mapped, LIB / "educational.v")]:
        run("iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb",
            "-o", work / "sim", *sources, "tb.sv")
        traces.append(run("vvp", "-N", work / "sim"))
    for trace in traces:
        if "PASS 8192" not in trace.splitlines():
            raise RuntimeError(trace)
    print("arrays: all 8192 inputs passed source, word, bit and mapped simulation, mapped proof UNSAT")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        check(Path(tmp))
