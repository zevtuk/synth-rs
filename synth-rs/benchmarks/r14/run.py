"""Compare source, word and mapped simulation for the R14 specializations."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
LIB = ROOT / "examples/techlib"


def run(*cmd):
    return subprocess.check_output(cmd, cwd=HERE, text=True, timeout=120)


def check(work, override):
    flags = "-P D=3" if override else ""
    word, mapped = work / "word.sv", work / "mapped.sv"
    script = (f"read_liberty {LIB}/educational.lib; read_verilog sizes.sv; "
              f"read_verilog lanes.sv; synth -frontend slang -top top {flags}; "
              f"write_verilog {word}; bitblast; aig; techmap; equiv; write_verilog {mapped}")
    log = run(ROOT / "target/release/synth-rs", "-p", script)
    if "active mapped proof Equivalent (UNSAT)" not in log:
        raise RuntimeError(log)
    defines = ["-DAW=2", "-DMASK=3"] if override else ["-DAW=3", "-DMASK=7"]
    for sources in [(word,), (mapped, LIB / "educational.v"), ("sizes.sv", "lanes.sv")]:
        original = sources[0] == "sizes.sv"
        if original and override:
            defines.append("-DOVERRIDE")
        try:
            run("iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb", *defines,
                "-o", work / "sim", *sources, "tb.sv")
        except subprocess.CalledProcessError:
            if not original:
                raise
            # Older Icarus versions cannot parse parameter type declarations.
            print("Using Verilator for source simulation")
            run("verilator", "--binary", "--timing", "--top-module", "tb", "-Wno-fatal",
                "--Mdir", work / "obj", *defines, *sources, "tb.sv")
            trace = run(work / "obj/Vtb")
        else:
            trace = run("vvp", "-N", work / "sim")
        if "PASS 256" not in trace.splitlines():
            raise RuntimeError(trace)
    print(f"D={3 if override else 5} source, word and mapped simulation passed, mapped proof UNSAT")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        for override in (False, True):
            check(Path(tmp), override)
