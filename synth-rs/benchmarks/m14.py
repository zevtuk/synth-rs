#!/usr/bin/env python3
"""M14 native, startup, simulation and external formal regression on the frozen corpus."""
import json
import os
from pathlib import Path
import shutil
import tempfile

import audit_m12
import compat
import corpus
from corpus import require
import formal_m12
import m13
import profiling
import run

ROOT = m13.ROOT.parent / "m14"
NEW = {"arbiter": ("tb_arbiter.sv", 769), "uart_tx": ("tb_uart_tx.sv", 31245)}
QUALIFY = NEW.keys() | {"axis_register"}
MAPPED = m13.MAPPED | NEW.keys()
DEPTH = 12


def flow(case):
    script = compat.flow(case)
    if case["top"] in QUALIFY:
        return script.replace("; bitblast;", " -assume-reset rst high; bitblast;")
    return script


def formal_command(case):
    top = case["top"]
    if top not in NEW:
        return m13.formal_command(case)
    # A stronger source model permits every initial state on both sides.
    return ["yosys", "-Q", "-T", "-p",
            f"read_verilog -sv {' '.join(case['sources'])}; hierarchy -top {top}; proc; flatten; "
            f"setattr -unset init w:*; rename {top} gold; read_verilog -sv ../educational.v mapped.v; "
            f"rename {top} gate; proc; miter -equiv -flatten gold gate miter; hierarchy -top miter; "
            "opt; check -assert; select -assert-none a:init; "
            f"sat -verify -prove trigger 0 -seq {DEPTH} -prove-skip 1 -set-at 1 in_rst 1"]


def simulate(folder, case):
    top = case["top"]
    if top not in NEW:
        return m13.simulate(folder, case)
    bench, count = NEW[top]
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


def check_external(case, row):
    top = case["top"]
    if top in compat.MAPPINGS:
        return audit_m12.check_external(case, row)
    bench, count = (m13.BENCHES | NEW)[top]
    audit_m12.check_simulation(case, row, bench, count, run.digest(run.ROOT / "benchmarks/generated" / bench))
    if top in NEW:
        formal = row["formal"]
        log = formal["stdout"]
        require(formal["command"] == formal_command(case) and formal_m12.passed(formal)
                and log.count("No constraints for initial state found.") == 1
                and log.count("Import set-constraint for this timestep:") == 1
                and log.count("Setting up time step ") == DEPTH
                and log.count("Import proof-constraint:") == DEPTH - 1, top + " reset window")
    else:
        m13.check_formal(case, row)
        if top == "cc_popcount":
            require(row["aig_sha256"] == run.digest(m13.ROOT / "popcount.aig"), "popcount miter")
    return count


def classify(case, result, emitted):
    top = case["top"]
    if top not in QUALIFY:
        return compat.classify(case, result, emitted)
    script = flow(case)
    require(result["command"][1:] == ["--profile", "-p", script], "wrong startup command")
    log, stderr = result["stdout"], result["stderr"]
    if top == "axis_register":
        error = compat.diagnostic(stderr)
        require(result["exit_code"] == 1 and not emitted and error and error["code"] == "E_EQUIV"
                and "post-reset output mismatch: AfterReset replayed counterexample" in error["message"]
                and "synth: validated" not in log, "axis_register rejection")
        return dict(status="unsafe_startup", diagnostic=error)
    require(result["exit_code"] == 0 and emitted, top + " failed: " + stderr[-250:])
    trace = profiling.parse(stderr, script)
    synth = next(p for p in trace if p["command"] == "synth")
    blast = next(p for p in trace if p["command"] == "bitblast")
    # The first query checks the private bitblast. Each failed relation
    # stops at the first SAT result. All three final obligations must hold.
    expected = ["UNSAT"]
    if top == "uart_tx":
        expected += ["SAT", "UNSAT", "UNSAT", "SAT", "UNSAT", "UNSAT", "SAT"]
    expected += ["UNSAT"] * 3
    require([q["outcome"] for q in synth["queries"]] == expected, top + " startup proofs")
    require(len(blast["queries"]) == 2 and blast["queries"][1]["outcome"] == "UNSAT",
            top + " synchronous controls")
    controls = blast["queries"].pop()
    require(f'{controls["decisions"]} decisions, {controls["conflicts"]} conflicts, effective loads UNSAT'
            in log, top + " control statistics")
    synth["queries"] = []
    profiling.validate(log, trace, run.STAGES)
    return dict(status="mapped", metrics=run.metrics(log, top), startup_queries=len(expected))


def main():
    os.environ["LC_ALL"] = "C"
    manifest, files = corpus.load()
    binary = compat.build()
    work = run.ROOT / "build"
    work.mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="m14.", dir=work))
    print(f"Artifacts: {work}", flush=True)
    for name in ("educational.lib", "educational.v"):
        shutil.copyfile(run.ROOT / "examples/techlib" / name, work / name)
    previous = json.loads((m13.ROOT / "native.json").read_bytes())["cases"]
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
        result = compat.invoke(folder, [os.path.relpath(binary, folder), "--profile", "-p", flow(case)])
        mapped = folder / "mapped.v"
        row = dict(inputs={f: run.digest(folder / f) for f in case["sources"]}, native=result)
        report["cases"][top] = row
        try:
            row.update(classify(case, result, mapped.exists()))
            if top in MAPPED:
                require(row["status"] == "mapped", top + " mapping missing")
                row.update(mapped_sha256=run.digest(mapped), mapped_verilog=mapped.read_text())
                row["simulation"] = simulate(folder, case)
                row["formal"] = compat.invoke(folder, formal_command(case))
                if top == "cc_popcount" and (folder / "proof.aig").exists():
                    row["aig_sha256"] = run.digest(folder / "proof.aig")
                    row["abc"] = compat.invoke(folder, m13.ABC)
                check_external(case, row)
                if top in m13.MAPPED:
                    require(row["mapped_sha256"] == previous[top]["mapped_sha256"], "M13 mapping changed")
            elif top != "axis_register":
                require(row["status"] == "unsupported" and row["diagnostic"] == previous[top]["diagnostic"],
                        "unexpected rejection")
        except (ValueError, KeyError) as exc:
            row["error"] = str(exc)
            bad = True
        print(top, row.get("status"), row.get("error", ""), flush=True)
        (work / "native.json").write_text(json.dumps(report, indent=2) + "\n")
    return int(bad)


if __name__ == "__main__":
    raise SystemExit(main())
