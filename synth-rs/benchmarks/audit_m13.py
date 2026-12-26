#!/usr/bin/env python3
"""Verify M13 word probes, native results and M11 regression evidence offline."""
import json
from pathlib import Path

from audit import digest, require
import audit_m12
import compat
import corpus
import m13
from m13 import ROOT
import run


def check_probes(cases):
    for stage, expected in [("arithmetic", compat.MAPPINGS),
                            ("generated", m13.MAPPED - {"cc_popcount"})]:
        report = json.loads((ROOT / (stage + ".json")).read_bytes())
        require(report["manifest_sha256"] == run.digest(corpus.MANIFEST)
                and report["cases"].keys() == cases.keys(), stage)
        for top, case in cases.items():
            result = report["cases"][top]
            script = "".join(f"read_verilog {s}; " for s in case["sources"]) + "synth -top " + top
            require(result["command"][1:] == ["-p", script], stage + " command")
            if top in expected:
                require(result["exit_code"] == 0 and f"validated word netlist for '{top}'"
                        in result["stdout"] and not result["stderr"], stage + " " + top)
            else:
                require(result["exit_code"] == 1 and compat.diagnostic(result["stderr"]), top)


def check_native(report):
    manifest, files = corpus.load()
    cases = {c["top"]: c for c in manifest["cases"]}
    require(len(cases) == 17 and report["cases"].keys() == cases.keys(), "corpus coverage")
    require(report["timeout_s"] == 60 and report["yosys"] and report["abc"], "tools")
    for key, path in [("manifest", corpus.MANIFEST), ("runner", Path(m13.__file__)),
                      ("library", run.ROOT / "examples/techlib/educational.lib"),
                      ("models", run.ROOT / "examples/techlib/educational.v")]:
        require(report[key + "_sha256"] == run.digest(path), key)
    old = json.loads((compat.EVIDENCE / "m129.json").read_bytes())["cases"]
    proofs = samples = 0
    checked = set()
    for top, case in cases.items():
        row = report["cases"][top]
        require(row["inputs"] == {s: digest(files[case["project"] + "/" + s]) for s in case["sources"]},
                top + " inputs")
        measured = compat.classify(case, row["native"], "mapped_verilog" in row)
        require("error" not in row and all(row[k] == v for k, v in measured.items()), top + " verdict")
        if top not in m13.MAPPED:
            require(row["status"] == "unsupported" and row["first_failure"] == "synth -top " + top
                    and not {"mapped_sha256", "simulation", "formal"}.intersection(row), top + " rejection")
            continue
        require(row["status"] == "mapped" and row["metrics"]["proofs"] == 11
                and digest(row["mapped_verilog"].encode()) == row["mapped_sha256"], top + " mapping")
        proofs += row["metrics"]["proofs"]
        if top in compat.MAPPINGS:
            require(row["mapped_sha256"] == old[top]["mapped_sha256"], top + " M12 mapping")
            samples += audit_m12.check_external(case, row)
        else:
            bench, count = m13.BENCHES[top]
            audit_m12.check_simulation(case, row, bench, count,
                                       run.digest(run.ROOT / "benchmarks/generated" / bench))
            m13.check_formal(case, row)
            if top == "cc_popcount":
                require(row["aig_sha256"] == run.digest(ROOT / "popcount.aig"), "miter")
            samples += count
        checked.add(top)
    qualifying = checked - set(manifest["smoke_tops"])
    require(checked == m13.MAPPED and len(qualifying) == 10, "qualification")
    return len(checked), len(qualifying), proofs, samples


if __name__ == "__main__":
    check_probes({c["top"]: c for c in corpus.load()[0]["cases"]})
    native = json.loads((ROOT / "native.json").read_bytes())
    mapped, qualified, proofs, samples = check_native(native)
    print(f"{mapped}/17 mapped, {qualified} qualifying, {proofs} proofs, {samples} checks per representation")
    print(f'{audit_m12.check_regression(native, ROOT / "regression.tar.gz")} M11 regression trials matched')
