"""Check flag handling and fail-closed, ordered diagnostics on budget exhaustion."""
import argparse
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from measure import CLI, prepare
from spans import parse


def check(work, ibex, original):
    for flags in (["--proof-jobs"], ["--proof-jobs", "0"], ["--proof-jobs", "-1"],
                  ["--proof-jobs", "4", "--memory-mib", "0"],
                  ["--proof-jobs", "4", "--proof-jobs", "2"]):
        r = subprocess.run([CLI, *flags, "-p", "stat"], capture_output=True)
        if r.returncode != 2 or b"E_CLI" not in r.stderr:
            raise ValueError(flags)
    if ibex:
        scripts, _ = prepare(work, "default", None)
        start = scripts["1"].split("; stat;", 1)[0] + "; bitblast"
    else:
        (work / "in.sv").write_text("module m(input a,b,output y); assign y=a&b; endmodule\n")
        start = "read_verilog in.sv; synth; bitblast"
    out = work / "result.sv"
    out.write_text("previous")
    cmd = start + "; sat_limits 0 100 100; aig; write_verilog result.sv"
    variants = [(CLI, []), (CLI, ["--proof-jobs", "4", "--memory-mib", "1"]),
                (CLI, ["--proof-jobs", "4", "--memory-mib", "64"])]
    if original:
        variants.insert(0, (original.resolve(), []))
    reference = None
    for binary, flags in variants:
        p = subprocess.run([binary, *flags, "--trace", "-p", cmd], cwd=work, text=True,
                           capture_output=True, timeout=180)
        lines = p.stderr.splitlines()
        errors = [s for s in lines if not s.startswith("R66_V1 ")]
        spans = parse("\n".join(s for s in lines if s.startswith("R66_V1 ")))
        if (p.returncode != 1 or "E_LIMIT" not in p.stderr or "SAT unknown" not in p.stderr
                or out.read_text() != "previous"):
            raise ValueError(p.stderr[-1000:])
        if ibex and ("aig partition for cell" not in p.stderr or
                     any(s.name == "worker" for s in spans) != (flags[-1:] == ["64"])):
            raise ValueError("unexpected partition failure or scheduler route")
        if reference and reference != (p.stdout, errors):
            raise ValueError("first failure changed")
        reference = (p.stdout, errors)
    print("PASS", "Ibex" if ibex else "tiny", *reference[1])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ibex", action="store_true")
    parser.add_argument("--original", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory() as tmp:
        check(Path(tmp), args.ibex, args.original)
