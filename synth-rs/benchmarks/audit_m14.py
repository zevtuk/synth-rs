#!/usr/bin/env python3
"""Check M14 qualification, source-to-mapping comparisons and prior mappings offline."""
import json
from pathlib import Path

from audit import digest, require
import audit_m12
import corpus
import m13
import m14
from m14 import ROOT
import run


def check_native(report):
    manifest, files = corpus.load()
    previous = json.loads((m13.ROOT / "native.json").read_bytes())["cases"]
    require(report["timeout_s"] == 60 and report["yosys"] and report["abc"], "tool contract")
    for key, path in [("manifest", corpus.MANIFEST), ("runner", Path(m14.__file__)),
                      ("library", run.ROOT / "examples/techlib/educational.lib"),
                      ("models", run.ROOT / "examples/techlib/educational.v")]:
        require(report[key + "_sha256"] == run.digest(path), key)
    cases = {c["top"]: c for c in manifest["cases"]}
    require(len(cases) == 17 and report["cases"].keys() == cases.keys(), "coverage")
    proofs = samples = 0
    mapped = set()
    for top, case in cases.items():
        row = report["cases"][top]
        require(row["inputs"] == {s: digest(files[case["project"] + "/" + s]) for s in case["sources"]},
                top + " inputs")
        measured = m14.classify(case, row["native"], "mapped_verilog" in row)
        require("error" not in row and all(row[k] == v for k, v in measured.items()), top + " verdict")
        if top not in m14.MAPPED:
            require(not {"mapped_sha256", "simulation", "formal"}.intersection(row), top + " rejected output")
            if top != "axis_register":
                require(row["status"] == "unsupported" and row["diagnostic"] == previous[top]["diagnostic"],
                        top + " diagnostic")
            continue
        text = row["mapped_verilog"]
        require(row["status"] == "mapped" and row["metrics"]["proofs"] == 11
                and digest(text.encode()) == row["mapped_sha256"], top + " mapping")
        if top in m13.MAPPED:
            require(row["mapped_sha256"] == previous[top]["mapped_sha256"], top + " M13 hash")
        else:
            relation = ("all state equal. Attempts 1" if top == "arbiter"
                        else "unreset state equal when bit_cnt != 0. Attempts 4")
            contract = ("assume rst high on first posedge clk. All outputs proven from that edge. "
                        + relation + ". Base, observation, step UNSAT")
            require(text.startswith("// " + contract + "\n") and
                    all(prefix + contract in row["native"]["stdout"].splitlines()
                        for prefix in ("reset: ", "reset contract: ")), top + " reset contract")
        proofs += row["metrics"]["proofs"]
        samples += m14.check_external(case, row)
        mapped.add(top)
    qualifying = mapped - set(manifest["smoke_tops"])
    require(mapped == m14.MAPPED and len(qualifying) == 12, "qualification")
    return len(mapped), len(qualifying), proofs, samples


if __name__ == "__main__":
    native = json.loads((ROOT / "native.json").read_bytes())
    mapped, qualified, proofs, samples = check_native(native)
    print(f"{mapped}/17 mapped, {qualified} qualifying, {proofs} stage proofs, {samples} checks per representation")
    print(f'{audit_m12.check_regression(native, ROOT / "regression.tar.gz")} M11 regression trials matched')
