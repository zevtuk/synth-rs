"""Quick scheduling and failure checks on a real release CLI."""
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from spans import analyze, parse

ROOT = HERE.parents[1]


def check(work):
    (work / "input.sv").write_text(
        "module m(input [7:0] a,b,output logic [7:0] y); assign y=a+b; endmodule\n")
    (work / "bad.sdc").write_text("invalid_command\n")
    (work / "cells.lib").write_bytes((ROOT / "examples/techlib/educational.lib").read_bytes())
    script = ("read_liberty cells.lib; read_verilog input.sv; synth_auto -adder auto "
              "-jobs {} -memory-mib {} {}; equiv; write_verilog result.v")
    output = work / "result.v"

    def run(jobs, memory, extra="", traced=True):
        output.unlink(missing_ok=True)
        flags = ["--trace"] if traced else []
        return subprocess.run([ROOT / "target/release/synth-rs", *flags, "-p",
                               script.format(jobs, memory, extra)],
                              cwd=work, text=True, capture_output=True)

    plain = run(1, 512, traced=False)
    if plain.returncode or plain.stderr or "active mapped proof Equivalent (UNSAT)" not in plain.stdout:
        raise ValueError(plain.stderr or "missing serial proof")
    reference = output.read_bytes()
    reservation = None
    for jobs, slots in [(4, 1), (4, 2), (12, 3), (1, 1)]:
        memory = 1 if reservation is None else 2*reservation if slots == 2 else 512
        trial = run(jobs, memory)
        if trial.returncode or trial.stdout != plain.stdout or output.read_bytes() != reference:
            raise ValueError(trial.stderr or "selection or output changed")
        spans = parse(trial.stderr)
        dag = analyze(spans, spans[0].end)
        reservation, = [s.size for s in spans if s.name == "budget.trial_mib"]
        admitted, = [s.size for s in spans if s.name == "budget.slots"]
        if slots != admitted or len(dag["batches"]) != int(slots > 1):
            raise ValueError("bad admission")
        if slots == 1 and len({s.worker for s in spans}) != 1:
            raise ValueError("unexpected worker on serial path")

    # A bad constraint fails inside the parallel region. The serial prefix
    # and error must survive cancellation, and export must not run.
    errors = []
    for jobs in (1, 2, 4):
        bad = run(jobs, 512, "-sdc bad.sdc", traced=False)
        if bad.returncode != 1 or output.exists() or "adder ripple" not in bad.stderr:
            raise ValueError(bad.stderr or "unexpected export")
        errors.append((bad.stdout, bad.stderr))
    if len(set(errors)) != 1:
        raise ValueError("different first failure")


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        check(Path(folder))
    print("PASS bounded scheduling, serial equivalence and fail-closed export")
