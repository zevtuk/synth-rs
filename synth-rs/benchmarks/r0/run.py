"""Print the R0 direct native baseline. See docs/synth-rs/R0.md."""
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory
import re
import shutil

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = ROOT / "target/debug/synth-rs"
EXAMPLES = ROOT / "examples"
FIXTURES = ROOT / "crates/elaborate/tests/fixtures"

# Small invalid designs are kept next to their expected diagnostic classes.
NEGATIVE = {
    "unknown": ("E_UNSUPPORTED", "assign y=1'bx;"),
    "bad_index": ("E_WIDTH", "wire [2:0] v; assign v=0; assign y=v[{a,b}];"),
    "latch": ("E_LATCH", "always_comb if (a) y=b;"),
    "drivers": ("E_MULTIDRIVER", "assign y=a; assign y=b;"),
    "undriven": ("E_UNDRIVEN", "wire z; assign y=z;"),
    "cycle": ("E_LOOP", "assign y=~y;"),
    "missing_child": ("E_HIER", "missing u(a,y);"),
    "blocking_state": ("E_STATE", "always_ff @(posedge a) y=b;"),
    "unsupported": ("E_UNSUPPORTED", "initial y=0;"),
}


def invoke(work, *cmd):
    return run(cmd, cwd=work, text=True, capture_output=True, timeout=60)


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def simulate(work, top, source):
    compile_sv = invoke(work, "iverilog", "-g2012", "-gstrict-expr-width",
                        "-s", "tb_" + top, "-o", "sim", source, "tb.sv")
    require(compile_sv.returncode == 0, compile_sv.stderr)
    sim = invoke(work, "vvp", "sim")
    lines = sim.stdout.splitlines()
    require(sim.returncode == 0 and len(lines) == 1 and
            lines[0].startswith("PASS: " + top + " "), sim.stdout + sim.stderr)
    return lines[0]


def positive(work, top):
    folder = {"comb": FIXTURES, "bank": FIXTURES, "memory": EXAMPLES}.get(top, HERE)
    shutil.copyfile(folder / f"{top}.sv", work / "input.sv")
    bench = HERE if folder == HERE else EXAMPLES
    shutil.copyfile(bench / f"tb_{top}.sv", work / "tb.sv")
    flags = " -assume-reset rst high" if top == "startup" else ""
    result = invoke(work, CLI, "-p", f"read_verilog input.sv; synth -top {top}{flags}; "
                    "write_verilog word.sv; bitblast; stat; write_verilog bit.sv")
    log = result.stdout
    require(result.returncode == 0, log + result.stderr)
    for prefix in ["top:", "bitblast:"]:
        line = next((x for x in log.splitlines() if x.startswith(prefix)), "")
        require(line and (prefix == "top:" or "proof Equivalent (UNSAT)" in line), log)
        print(line)
    for prefix, proof in {
        "memory": [("memory:", "proof Equivalent (UNSAT)")],
        "startup": [("reset:", "Base, observation, step UNSAT"),
                    ("sync controls:", "effective loads UNSAT")],
    }.get(top, []):
        line = next((x for x in log.splitlines() if x.startswith(prefix)), "")
        require(proof in line, log)
        print(line)
    traces = [simulate(work, top, src) for src in ("input.sv", "word.sv", "bit.sv")]
    require(len(set(traces)) == 1, str(traces))
    print(traces[0], "(source, word, bit)")


def negative(work, name, expected, source, command="synth"):
    (work / f"{name}.sv").write_text(source)
    result = invoke(work, CLI, "-p",
                    f"read_verilog {name}.sv; {command}; write_verilog invalid.sv")
    require(result.returncode > 0 and not (work / "invalid.sv").exists()
            and re.search(rf"{name}\.sv:\d+:\d+: {expected}:", result.stderr), result.stdout + result.stderr)
    if name == "unsafe_start":
        require("AfterReset replayed counterexample" in result.stderr, result.stderr)
    print(name, result.stderr.strip())


def main():
    for top in ("accumulator", "ports", "lanes", "ordering", "comb", "bank", "memory", "startup"):
        with TemporaryDirectory() as tmp:
            positive(Path(tmp), top)
    with TemporaryDirectory() as tmp:
        for name, (expected, body) in NEGATIVE.items():
            negative(Path(tmp), name, expected,
                     f"module bad(input a,b, output logic y);\n{body}\nendmodule\n")
        startup = (HERE / "startup.sv").read_text()
        negative(Path(tmp), "unqualified", "E_RESET", startup)
        negative(Path(tmp), "unsafe_start", "E_EQUIV",
                 """module startup(input clk, rst, d, output y);
    reg q=1, r=1;
    always @(posedge clk) begin
        if (rst) q <= 0;
        else begin q <= d; r <= d; end
    end
    assign y=q ^ r;
endmodule
""",
                 "synth -top startup -assume-reset rst high")


if __name__ == "__main__":
    main()
