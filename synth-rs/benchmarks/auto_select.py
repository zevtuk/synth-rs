"""Verify automatic choices against independently measured P3 netlists."""
import argparse
import json
from pathlib import Path
import re

import compare
import crossover
import run


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    out = args.output.resolve()
    source, miters, proofs, report = crossover.prepare(out)
    ref = json.loads(Path(__file__).with_name("reductions-reference.json").read_text())
    if report["library_sha256"] != ref["library_sha256"]:
        raise ValueError("P3 library changed")
    for case in ref["results"]:
        width = case["width"]
        expected = {name: row["native"] for name, row in case["rows"].items()}
        tests = [("area", "", "csa63")]
        if width == 256:
            tests += [("depth", "-objective depth", "balanced"),
                      ("capped", "-max-area 1731 -max-depth 28", "csa31")]
        for label, options, winner in tests:
            folder = out / f"{width}-{label}"
            (folder / "src").mkdir(parents=True)
            (folder / "src/cc_popcount.sv").write_text(compare.specialize(source, width))
            script = ("read_liberty ../educational.lib; read_verilog src/cc_popcount.sv; "
                      f"synth_auto -top cc_popcount {options}; stat; write_verilog mapped.v")
            elapsed = crossover.invoke(folder, "select", [compare.CLI, "-p", script])
            log = (folder / "select.log").read_text()
            candidates = re.findall(r"^synth_auto: candidate (\w+) area (\S+) depth (\d+)", log, re.M)
            if [name for name, _, _ in candidates] != list(expected):
                raise ValueError("missing or duplicate reduction")
            for name, area, depth in candidates:
                if (float(area), int(depth)) != (expected[name]["area"], expected[name]["depth"]):
                    raise ValueError((width, name, area, depth))
            if f"synth_auto: selected {winner} " not in log:
                raise ValueError(f"unexpected winner for {width} {options}")
            crossover.invoke(folder, "measure", ["yosys", "-p", compare.MEASURE])
            stats = compare.measurements(folder, width)
            checks = compare.verify(folder, width, miters["synth-rs"], proofs["synth-rs"])
            row = dict(width=width, options=options, selected=winner, elapsed_ms=elapsed, **stats, **checks)
            for key in ("area", "depth", "cells", "source_sha256", "mapped_sha256"):
                if row[key] != expected[winner][key]:
                    raise ValueError((folder, key))
            report["results"].append(row)
            print(width, label, winner, row["area"], row["depth"], "equivalent", flush=True)
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
