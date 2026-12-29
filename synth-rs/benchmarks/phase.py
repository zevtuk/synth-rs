"""P8 validation and paired resource measurements for Liberty polarity rewrites."""
import argparse
import json
from pathlib import Path
import re

import qor
from recovery import archive
import run
import runtime


def compare(report):
    baseline = archive("sharing-reference.json")
    for key in ("liberty", "sta", "yosys", "abc", "iverilog"):
        if report[key] != baseline[key]:
            raise ValueError(f"changed evaluator: {key}")
    pairs = []
    for old, new in zip(baseline["rows"], report["rows"], strict=True):
        if any(old[k] != new[k] for k in ("family", "width", "flow", "rtl", "vectors")):
            raise ValueError("changed fixture")
        if new["status"] != "ok" or new["proof"] != "equivalent":
            raise ValueError("unverified mapping")
        if new["flow"] == "abc" and new["mapped"] != old["mapped"]:
            raise ValueError("changed ABC baseline")
        if new["area"] > old["area"] or old["delay_ns"] <= 1 < new["delay_ns"]:
            raise ValueError("area regression or lost setup closure")
        for a, b in zip(old.get("searches", []), new.get("searches", []), strict=True):
            if a["k"] != b["k"] or a["timing"] != b["timing"]:
                raise ValueError("changed timing search")
            if not 0 <= b["recovery"] - a["recovery"] <= 63:
                raise ValueError("phase trial budget exceeded")
        if new["flow"] == "auto":
            if (new["selected"] != old["selected"] or new["area"] >= old["area"]
                    or new["delay_ns"] > old["delay_ns"] or new["native_ns"] > 1):
                raise ValueError("automatic mapping failed paired comparison")
            pairs.append((old, new))
    return pairs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="P7 release executable")
    parser.add_argument("carry", type=Path, help="P8 qor.py --carry directory")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    report = json.loads((args.carry / "report.json").read_text())
    pairs = compare(report)
    lib = (args.carry / "cells.lib").resolve()
    baseline = args.baseline.resolve()
    report["p7"] = run.digest(baseline)
    if (report["p7"] != archive("sharing-reference.json")["cli"]
            or run.digest(lib) != report["liberty"] or run.digest(qor.CLI) != report["cli"]):
        parser.error("binary or library digest mismatch")
    args.output.mkdir(parents=True)
    (args.output / "cells.lib").symlink_to(lib)
    samples = report["paired"] = {}
    for i, (old, new) in enumerate(pairs):
        case = f"{new['family']}-{new['width']}"
        sample = samples[case] = {}
        modes = [("p7", baseline, old), ("p8", qor.CLI, new)]
        for name, cli, ref in reversed(modes) if i % 2 else modes:
            sample[name], log = runtime.measure(args.output / f"{case}-{name}", cli, 4, ref)
            if name == "p8":
                # One reduction per fixture. Reports precede the corresponding score.
                for block in log.split("area recovery:")[1:]:
                    if f"adder {new['selected']} worst setup" in block:
                        match = re.search(r"phase rewriting: trials (\d+) changes (\d+)", block)
                        if not match or not int(match[2]):
                            raise ValueError("missing rewrite evidence")
                        sample.update(trials=int(match[1]), changes=int(match[2]))
                        break
                else:
                    raise ValueError("missing selected architecture")
        print(case, sample, flush=True)
    (args.output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main()
