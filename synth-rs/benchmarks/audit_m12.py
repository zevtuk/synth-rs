#!/usr/bin/env python3
"""Reconstruct M12 qualification and compare the archived M11 regression offline."""

import json
from pathlib import Path

from audit import digest, require
from audit_m11 import ROOT as M11, group, read_archive, validate_run
import compat
import corpus
import formal_m12
import run

ROOT = compat.EVIDENCE


def check_external(case, row):
    top = case["top"]
    bench, count = compat.BENCHES[top]
    text = (corpus.DIRECTORY / bench).read_text().replace("DUT_MODULE", top)
    check_simulation(case, row, bench, count, digest(text.encode()))
    check_proof(case, row)
    return count


def check_simulation(case, row, bench, count, bench_digest):
    top = case["top"]
    sim = row["simulation"]
    require(sim["passed"] and sim["bench"] == bench and sim["sha256"] == bench_digest,
            top + " bench")
    calls = sim["calls"]
    require(len(calls) == 4 and all(c["exit_code"] == 0 for c in calls), top + " simulator exit")
    for name, sources, offset in [("rtl", case["sources"], 0), ("mapped", ["mapped.v", "../educational.v"], 2)]:
        binary = name + ".sim"
        require(calls[offset]["command"] == ["iverilog", "-g2012", "-gstrict-expr-width",
                "-s", "tb", "-o", binary, *sources, bench], top + " compile")
        call = calls[offset + 1]
        require(call["command"] == ["vvp", "-N", binary] and call["stdout"] == f"PASS {count}\n",
                top + " simulation")


def check_proof(case, row):
    top = case["top"]
    formal = row["formal"]
    require(formal["command"] == formal_m12.command(case) and formal_m12.passed(formal), top + " proof")
    if case["kind"] == "seq":
        depth, skip, _ = formal_m12.WINDOWS[top]
        require(0 <= skip < depth and formal["stdout"].count("Setting up time step ") == depth
                and formal["stdout"].count("Import proof-constraint:") == depth - skip,
                top + " bounded window")


def check_native(report):
    manifest, files = corpus.load()
    previous = json.loads((ROOT / "m128.json").read_bytes())
    for key, path in [("manifest", corpus.MANIFEST), ("runner", Path(compat.__file__)),
                      ("formal", Path(formal_m12.__file__)),
                      ("library", run.ROOT / "examples/techlib/educational.lib"),
                      ("models", run.ROOT / "examples/techlib/educational.v")]:
        require(report[key + "_sha256"] == run.digest(path), key)
    cases = {c["top"]: c for c in manifest["cases"]}
    require(len(cases) == 17 and cases.keys() == report["cases"].keys(), "corpus coverage")
    require(report["timeout_s"] == 60 and report["yosys"], "external tools")
    checked = set()
    proofs = samples = 0
    for top, case in cases.items():
        row = report["cases"][top]
        old = previous["cases"][top]
        require(row["inputs"] == {s: digest(files[case["project"] + "/" + s]) for s in case["sources"]},
                top + " inputs")
        measured = compat.classify(case, row["native"], "mapped_verilog" in row)
        require("error" not in row and all(row[k] == v == old[k] for k, v in measured.items()),
                top + " native verdict")
        if top not in compat.MAPPINGS:
            require(row["status"] == "unsupported" and row["first_failure"] == "synth -top " + top
                    and not {"mapped_sha256", "simulation", "formal"}.intersection(row), top + " rejection")
            continue
        require(row["status"] == "mapped" and row["metrics"]["proofs"] == 11
                and digest(row["mapped_verilog"].encode()) == row["mapped_sha256"] == old["mapped_sha256"],
                top + " mapping")
        proofs += row["metrics"]["proofs"]
        samples += check_external(case, row)
        checked.add(top)
    qualifying = checked - set(manifest["smoke_tops"])
    require(checked == compat.MAPPINGS and len(qualifying) >= 6
            and {cases[t]["kind"] for t in qualifying} == {"comb", "seq"}, "qualification")
    return len(checked), len(qualifying), proofs, samples


def check_regression(report, path=ROOT / "regression.tar.gz"):
    archive = read_archive(path)
    baseline = group(read_archive(M11 / "regression.tar.gz"), "plain")
    trials = 0
    for mode in ("plain", "profile"):
        files = group(archive, mode)
        current = validate_run(files, mode == "profile")
        require(current["cli_sha256"] == report["cli_sha256"] and current["timeout_s"] == 60, mode)
        for name, key in [("educational.lib", "library_sha256"), ("educational.v", "models_sha256")]:
            require(files[name] == baseline[name] and digest(files[name]) == report[key], mode + name)
        for name, row in current["cases"].items():
            for filename in ("input.sv", "bench.sv", "mapped.v", "rtl.log", "mapped.log"):
                path = name + "/" + filename
                require(files[path] == baseline[path], mode + " changed " + path)
            trials += len(row["samples"])
    return trials


if __name__ == "__main__":
    native = json.loads((ROOT / "m129.json").read_bytes())
    mapped, qualified, proofs, samples = check_native(native)
    print(f"{mapped}/17 mapped, {qualified} qualifying, {proofs} proofs, {samples} checks per representation")
    print(f"{check_regression(native)} M11 regression trials matched")
