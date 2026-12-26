#!/usr/bin/env python3
"""Repeat the M12 contract with independent checks on the newly supported tops."""
import json
import os
from pathlib import Path
import re
import shutil
import tempfile

import compat
import corpus
from corpus import require
import formal_m12
import run

ROOT = compat.EVIDENCE.parent / "m13"
BENCHES = {"cc_onehot": ("tb_onehot.sv", 16), "priority_encoder": ("tb_encoder.sv", 16),
           "cc_popcount": ("tb_popcount.sv", 1793)}
MAPPED = compat.MAPPINGS | BENCHES.keys()
ABC = ["yosys-abc", "-c", "read_aiger proof.aig; collapse -r -o -B 3000000; strash; print_stats; sat"]


def formal_command(case):
    if case["top"] != "cc_popcount":
        cmd = formal_m12.command(case)
        if case["top"] == "cc_onehot":
            # The AST frontend cannot resolve the generated packed dimensions.
            cmd[1:1] = ["-m", "slang"]
            cmd[-1] = cmd[-1].replace("read_verilog -sv", "read_slang --top cc_onehot", 1)
        return cmd
    return ["yosys", "-Q", "-T", "-p",
            "read_verilog -sv src/cc_popcount.sv; rename cc_popcount gold; "
            "read_verilog -sv ../educational.v mapped.v; rename cc_popcount gate; "
            "proc; miter -equiv -flatten gold gate miter; hierarchy -top miter; "
            "opt; check -assert; techmap; opt; aigmap; clean; write_aiger proof.aig"]


def simulate(folder, case):
    if case["top"] not in BENCHES:
        return compat.simulate(folder, case)
    bench, count = BENCHES[case["top"]]
    shutil.copyfile(run.ROOT / "benchmarks/generated" / bench, folder / bench)
    calls = []
    for mode, sources in [("rtl", case["sources"]), ("mapped", ["mapped.v", "../educational.v"])]:
        binary = mode + ".sim"
        calls.append(compat.invoke(folder, ["iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb",
                                            "-o", binary, *sources, bench]))
        if calls[-1]["exit_code"] != 0:
            break
        calls.append(compat.invoke(folder, ["vvp", "-N", binary]))
        if calls[-1]["exit_code"] != 0:
            break
    passed = len(calls) == 4 and calls[1]["stdout"] == calls[3]["stdout"] == f"PASS {count}\n"
    return dict(bench=bench, sha256=run.digest(folder / bench), calls=calls,
                passed=passed and all(c["exit_code"] == 0 for c in calls))


def check_formal(case, row):
    formal = row["formal"]
    require(formal["command"] == formal_command(case) and formal["exit_code"] == 0, "formal command")
    if case["top"] == "cc_popcount":
        result = row["abc"]
        require(result["command"] == ABC and result["exit_code"] == 0 and
                re.search(r"i/o =\s+256/\s+1\s+lat =\s+0\s+and =\s+0\b", result["stdout"]) and
                re.search(r"^UNSATISFIABLE\s", result["stdout"], re.M), "popcount BDD proof")
    else:
        require(formal_m12.passed(formal), "Yosys proof")


def main():
    os.environ["LC_ALL"] = "C"
    manifest, files = corpus.load()
    previous = json.loads((compat.EVIDENCE / "m129.json").read_bytes())["cases"]
    binary = compat.build()
    (run.ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="m13.", dir=run.ROOT / "build"))
    print(f"Artifacts: {work}", flush=True)
    for name in ("educational.lib", "educational.v"):
        shutil.copyfile(run.ROOT / "examples/techlib" / name, work / name)
    report = dict(revision=run.output("git", "rev-parse", "HEAD"),
                  compiler_changes=run.output("git", "status", "--short", "--", "crates",
                                              "Cargo.toml", "Cargo.lock"),
                  rustc=run.output("rustc", "-V"), iverilog=run.output("iverilog", "-V").splitlines()[0],
                  vvp=run.output("vvp", "-V").splitlines()[0], yosys=run.output("yosys", "-V"),
                  abc=run.output("yosys-abc", "-c", "version"), cli_sha256=run.digest(binary),
                  manifest_sha256=run.digest(corpus.MANIFEST), runner_sha256=run.digest(Path(__file__)),
                  library_sha256=run.digest(work / "educational.lib"),
                  models_sha256=run.digest(work / "educational.v"), timeout_s=corpus.TIMEOUT, cases={})
    bad = False
    for case in manifest["cases"]:
        key, top = case["project"], case["top"]
        folder = work / top
        for f in case["sources"] + manifest["projects"][key]["notices"]:
            path = folder / f
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(files[f"{key}/{f}"])
        result = compat.invoke(folder, [os.path.relpath(binary, folder), "--profile", "-p", compat.flow(case)])
        mapped = folder / "mapped.v"
        row = dict(inputs={f: run.digest(folder / f) for f in case["sources"]}, native=result)
        report["cases"][top] = row
        try:
            row.update(compat.classify(case, result, mapped.exists()))
            if row["status"] == "mapped":
                row.update(mapped_sha256=run.digest(mapped), mapped_verilog=mapped.read_text())
                require(top in MAPPED, "unverified new mapping")
                row["simulation"] = simulate(folder, case)
                row["formal"] = compat.invoke(folder, formal_command(case))
                if top == "cc_popcount" and (folder / "proof.aig").exists():
                    row["aig_sha256"] = run.digest(folder / "proof.aig")
                    row["abc"] = compat.invoke(folder, ABC)
                check_formal(case, row)
                require(row["simulation"]["passed"], "simulation failed")
                if top in compat.MAPPINGS:
                    require(row["mapped_sha256"] == previous[top]["mapped_sha256"], "M12 mapping changed")
            else:
                require(top not in MAPPED and row["status"] == "unsupported" and
                        row["first_failure"] == "synth -top " + top, "unexpected rejection")
        except (ValueError, KeyError) as exc:
            row["error"] = str(exc)
            bad = True
        print(top, row.get("status"), row.get("error", ""), flush=True)
        (work / "native.json").write_text(json.dumps(report, indent=2) + "\n")
    return int(bad)


if __name__ == "__main__":
    raise SystemExit(main())
