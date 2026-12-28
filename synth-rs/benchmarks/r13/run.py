"""Check reproducibility and simulate the multi-file project at two widths."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIB = ROOT / "examples/techlib"


def run(*command):
    return subprocess.check_output(command, cwd=HERE, text=True, timeout=60)


def check(work, width):
    define = f"WIDTH={width}"
    word = work / "word.sv"
    mapped = work / "mapped.sv"
    baseline = None
    for mode, edition in [("file", 2017), ("single", 2023)]:
        script = (f"read_liberty {LIB}/educational.lib; read_verilog child.sv; "
                  f"read_verilog top.sv; synth -frontend slang -top top -I inc "
                  f"-D {define} -unit {mode} -std {edition}; write_verilog {word}; "
                  f"bitblast; aig; techmap; equiv; write_verilog {mapped}")
        for _ in range(2):
            log = run(ROOT / "target/release/synth-rs", "-p", script)
            if "active mapped proof Equivalent (UNSAT)" not in log:
                raise RuntimeError(log)
            outputs = word.read_bytes(), mapped.read_bytes()
            if baseline is not None and outputs != baseline:
                raise RuntimeError("inconsistent project output")
            baseline = outputs
    for sources in [("child.sv", "top.sv"), (word,), (mapped, LIB / "educational.v")]:
        run("iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb", "-Iinc",
            "-D" + define, "-o", work / "sim", *sources, "tb.sv")
        trace = run("vvp", "-N", work / "sim")
        if trace != f"PASS {1 << width}\n":
            raise RuntimeError(trace)
    print(f"{define} source, word and mapped simulation passed, mapped proof UNSAT")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        for width in (4, 8):
            check(Path(tmp), width)
