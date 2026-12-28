"""Simulate the original operator RTL and each emitted implementation."""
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
    script = (f"read_liberty {LIB}/educational.lib; read_verilog operators.sv; "
              f"synth -frontend slang -top operators; stat; write_verilog {word}; "
              f"bitblast; write_verilog {bits}; aig; techmap; stat; equiv; write_verilog {mapped}")
    log = run(ROOT / "target/release/synth-rs", "-p", script)
    if "active mapped proof Equivalent (UNSAT)" not in log:
        raise RuntimeError(log)
    for line in log.splitlines():
        if line.startswith(("top:", "bitblast:", "techmap:")):
            print(line)
    run("verilator", "--binary", "--timing", "--top-module", "tb", "-Wno-fatal",
        "--Mdir", work / "obj", "operators.sv", "tb.sv")
    traces = [run(work / "obj/Vtb")]
    for sources in [(word,), (bits,), (mapped, LIB / "educational.v")]:
        run("iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb",
            "-o", work / "sim", *sources, "tb.sv")
        traces.append(run("vvp", "-N", work / "sim"))
    for trace in traces:
        if "PASS 128" not in trace.splitlines():
            raise RuntimeError(trace)
    print("operators: all 128 inputs passed source, word, bit and mapped simulation, mapped proof UNSAT")


def check_wide(work):
    word = work / "wide_word.sv"
    run(ROOT / "target/release/synth-rs", "-p",
        f"read_verilog wide.sv; synth -frontend slang -top wide; write_verilog {word}")
    values = (-(1 << 31), -65537, -1, 0, 1, 3, 31, 32, (1 << 31) - 1)
    bench = work / "wide_tb.sv"

    def literal(n):
        return f"32'h{n & 0xffffffff:08x}"

    with bench.open("w") as out:
        print("module tb; reg signed [31:0] a,b; wire signed [31:0] q,r,c,s;"
              " wide dut(a,b,q,r,c,s); initial begin", file=out)
        for a in values:
            for b in values:
                q = abs(a) // abs(b) if b else 0
                if (a < 0) != (b < 0):
                    q = -q
                r = a - q * b if b else 0
                expected = ",".join(map(literal, (q, r, a**3, a >> (b & 63))))
                print(f"a={literal(a)}; b={literal(b)}; #1;"
                      f" if ({{q,r,c,s}} !== {{{expected}}})"
                      f' $fatal(1,"a={a} b={b} got %h %h %h %h",q,r,c,s);', file=out)
        print(' $display("PASS wide"); end endmodule', file=out)
    for source in ("wide.sv", word):
        run("iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb",
            "-o", work / "wide_sim", source, bench)
        trace = run("vvp", "-N", work / "wide_sim")
        if "PASS wide" not in trace.splitlines():
            raise RuntimeError(trace)
    print(f"wide: {len(values)**2} signed 32-bit cases passed source and word simulation")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        check(Path(tmp))
        check_wide(Path(tmp))
