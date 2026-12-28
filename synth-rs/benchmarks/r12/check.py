"""Run R12 after building the release CLI, coverage and parity examples."""
import argparse
from collections import Counter
from difflib import unified_diff
import json
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
BENCH = HERE.parent
ROOT = BENCH.parent
BIN = ROOT / "target/release"
STAGES = "elaboration import validation lowering mapping simulation proof".split()


def source(name):
    if name in ("arbiter", "uart_tx"):
        folder = BENCH / "external"
        cases = json.loads((folder / "manifest.json").read_text())["cases"]
        case = next(c for c in cases if c["top"] == name)
        with ZipFile(folder / "sources.zip") as archive:
            return "\n".join(archive.read(case["project"] + "/" + f).decode()
                             for f in case["sources"])
    fixtures = ROOT / "crates/elaborate/tests/fixtures"
    folder = {"comb": fixtures, "bank": fixtures, "memory": ROOT / "examples",
              "casts": BENCH / "r11"}.get(name, BENCH / "r0")
    return (folder / f"{name}.sv").read_text()


def baseline(slang):
    cmd = [sys.executable, "-B", BENCH / "r0/parity.py", "--m14"]
    if slang:
        cmd.append("--slang")
    log = subprocess.check_output(cmd, text=True, timeout=600)
    if slang:
        expected = (BENCH / "r11/results.txt").read_text()
        if log != expected:
            sys.exit("".join(unified_diff(expected.splitlines(True), log.splitlines(True),
                                          "R11", "actual")))
    return log


def check_inline(name, work):
    # Input width, output width and independent truth function for probes.
    cases = {"macro": (1,1,"!a"), "function": (1,1,"!a"), "gate": (1,1,"!a"),
             "interface": (1,1,"a"), "package": (2,1,"a[0]"),
             "packed_field": (2,1,"a[1]"), "divide": (4,4,"a/4'd3"),
             "early_exit": (2,1,"|a"), "wildcard": (2,1,"a[1]"),
             "index_write": (2,2,"a[0] ? {a[1],1'b0} : {1'b0,a[1]}")}
    if name == "async_ram":
        tb = """module tb; reg clk,a,d; wire y; probe dut(clk,a,d,y);
        initial begin clk=0;
          for(int i=0;i<8;i++)begin a=i[0];d=i[1];#1;clk=1;#1;
          if(y!==d)$fatal;clk=0;#1;end $display("PASS");$finish;end endmodule"""
    else:
        w, v, expected = cases[name]
        pins = "a[1],a[0]" if name == "index_write" else "a"
        tb = f"""module tb; reg [{w-1}:0] a; wire [{v-1}:0] y; probe dut({pins},y);
        initial begin for(int i=0;i<{1<<w};i++)begin a=i[{w-1}:0];#1;
        if(y!==({expected}))$fatal;end $display("PASS");$finish;end endmodule"""
    (work / "tb.sv").write_text(tb)
    for mapped in [False, True]:
        if not mapped and name in ("interface","early_exit"):
            cmd = ["verilator","--binary","--timing","--top-module","tb","-Wno-fatal","input.sv","tb.sv"]
            sim = ["obj_dir/Vtb"]
        else:
            files = ["mapped.sv", ROOT/"examples/techlib/educational.v"] if mapped else ["input.sv"]
            cmd = ["iverilog","-g2012","-s","tb","-o","sim",*files,"tb.sv"]
            sim = ["vvp","-N","sim"]
        subprocess.run(cmd, cwd=work, stdout=subprocess.DEVNULL, check=True, timeout=120)
        if "PASS" not in subprocess.check_output(sim,cwd=work,text=True,timeout=30).splitlines():
            raise RuntimeError(name)


def probe(row, frontend, work, stages):
    fixture = row["fixture"]
    project = re.fullmatch(r"r(2[0-5]):(\w+)", fixture)
    if project:
        number, top = project.groups()
        if frontend == "slang" or number == "23":
            trace = subprocess.check_output([sys.executable, "-B", BENCH / "r26/run.py",
                                            f"{number}:{frontend}"], text=True)
            if f"PASS {frontend} {top} source word bit mapped" not in trace.splitlines():
                raise ValueError(f"missing {frontend} {top} verification")
            print(trace, end="")
            stages.update(dict.fromkeys(STAGES, "pass"))
            if frontend == "native":
                stages["import"] = "n/a"
            return "pass"
        fixture = (BENCH / ("r"+number) / (top+".sv")).read_text()
    projects = {
        "r13:project": ("r13", "child.sv"),
        "r14:project": ("r14", "sizes.sv"),
        "r15:packet": ("r15", "packet.sv"),
        "r16:arrays": ("r16", "arrays.sv"),
        "r17:operators": ("r17", "operators.sv"),
        "r18:control": ("r18", "control.sv"),
        "r19:calls": ("r19", "calls.sv"),
    }
    if fixture in projects:
        folder, first = projects[fixture]
        if frontend == "slang":
            subprocess.run([sys.executable, "-B", BENCH / folder / "run.py"], check=True)
            stages.update(dict.fromkeys(STAGES, "pass"))
            return "pass"
        # Native parsing stops at the first unsupported source.
        fixture = (BENCH / folder / first).read_text()
    reference = fixture.startswith("r11:")
    top = fixture[4:] if reference else project[2] if project else "probe"
    reset = row.get("reset") == "rst high"
    (work / "input.sv").write_text(source(top) if reference else fixture + "\n")
    result = subprocess.run([BIN / "examples/coverage", frontend, top,
                             "reset" if reset else "plain"], cwd=work,
                            text=True, capture_output=True, timeout=60)
    trace = result.stdout.splitlines()
    for stage in trace:
        stages[stage] = "pass"
    if result.returncode:
        error = re.search(r"input.sv:\d+:\d+: (E_[A-Z_]+):", result.stderr)
        if result.returncode != 1 or not error or not trace:
            raise RuntimeError(result.stderr)
        if row["id"] == "unsafe_start" and "AfterReset replayed" not in result.stderr:
            raise RuntimeError(result.stderr)
        stages[trace[-1]] = error[1]
        return trace[-1] + ":" + error[1]
    flags = " -assume-reset rst high" if reset else ""
    script = (f"read_liberty {ROOT}/examples/techlib/educational.lib; read_verilog input.sv; "
              f"synth -frontend {frontend} -top {top}{flags}; bitblast; aig; techmap; equiv; write_verilog mapped.sv")
    mapped = subprocess.run([BIN / "synth-rs", "-p", script], cwd=work,
                            text=True, capture_output=True, timeout=120)
    if (mapped.returncode == 1 and "E_MAP: DFF" in mapped.stderr
            and "no compatible, drivable cell" in mapped.stderr):
        stages["mapping"] = "E_MAP"
        return "mapping:E_MAP"
    if mapped.returncode or "active mapped proof Equivalent (UNSAT)" not in mapped.stdout:
        raise RuntimeError(f"{top} {frontend} {mapped.stdout} {mapped.stderr}")
    stages["mapping"] = "pass"
    if not reference:
        check_inline(row["id"], work)
        stages["proof"] = stages["simulation"] = "pass"
    return "pass"


def report(matrix, slang, log):
    results = []
    ids = set()
    for row in matrix["rows"]:
        name = row["id"]
        if name in ids:
            raise ValueError(f"duplicate row {name}")
        ids.add(name)
        for frontend in (["native", "slang"] if slang else ["native"]):
            stages = dict.fromkeys(STAGES, "-")
            if frontend == "native":
                stages["import"] = "n/a"
            expected = row["expected"]
            if isinstance(expected, dict):
                expected = expected[frontend]
            if row["fixture"] and row["fixture"].startswith("r11:"):
                if row["fixture"] != "r11:" + name or not re.search(
                        rf"^{re.escape(name)} {frontend} UNSAT state=\d+", log, re.M):
                    raise ValueError(f"missing parity evidence for {name} {frontend}")
                stages["simulation"] = stages["proof"] = "pass"
            actual = "untested"
            if row["fixture"] is not None:
                with TemporaryDirectory() as tmp:
                    actual = probe(row, frontend, Path(tmp), stages)
            results.append(dict(id=name, frontend=frontend, stages=stages,
                                actual=actual, expected=expected))
    required = set(re.findall(r"^(\w+) native UNSAT", log, re.M))
    if required != {r["id"] for r in matrix["rows"] if (r["fixture"] or "").startswith("r11:")}:
        raise ValueError("R11 fixture inventory changed")
    return results


def markdown(results, edition):
    counts = Counter(r["actual"].split(":")[0] for r in results)
    lines = ["# R12 coverage", "", edition + " target. One row per fixture and frontend.",
             "", "Outcomes by success or first failing stage", "",
             *[f"- {k} {v}" for k, v in sorted(counts.items())], "",
             "See [the runner guide](README.md) for proof scope and known gaps.", "",
             "| Fixture | Frontend | Outcome | " + " | ".join(STAGES) + " |",
             "|---" * (3 + len(STAGES)) + "|"]
    for r in results:
        lines.append("| " + " | ".join([r["id"], r["frontend"], r["actual"], *r["stages"].values()]) + " |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--slang", action="store_true")
    parser.add_argument("--matrix", type=Path, default=HERE / "matrix.json")
    parser.add_argument("--out", type=Path, default=ROOT / "build/r12")
    args = parser.parse_args()
    matrix = json.loads(args.matrix.read_text())
    log = baseline(args.slang)
    results = report(matrix, args.slang, log)
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "parity.txt").write_text(log)
    (args.out / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    (args.out / "report.md").write_text(markdown(results, matrix["edition"]))
    errors = [f"{r['id']} {r['frontend']} expected {r['expected']}, got {r['actual']}"
              for r in results if r["actual"] != r["expected"]]
    if errors:
        sys.exit("\n".join(errors))
    print(f"{len(results)} expectations matched in {args.out}")


if __name__ == "__main__":
    main()
