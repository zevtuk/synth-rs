"""Verify grouped area recovery against P5 and replay automatic flows in pairs."""
import argparse
import json
from pathlib import Path
from statistics import median

import qor
import run
import runtime


def archive(name):
    return json.loads(Path(__file__).with_name(name).read_text())


def compare(report):
    # P5 replayed the P4 rows exactly apart from wall time and peak RSS.
    baseline = archive("adaptive-reference.json")
    for key in ("liberty", "sta", "yosys", "abc", "iverilog"):
        if report[key] != baseline[key]:
            raise ValueError(f"changed evaluator: {key}")
    automatic = []
    for old, new in zip(baseline["rows"], report["rows"], strict=True):
        if any(old[k] != new[k] for k in ("family", "width", "flow", "rtl", "vectors")):
            raise ValueError("different fixture")
        if new["proof"] != "equivalent" or new["status"] != "ok":
            raise ValueError("unverified mapping")
        if new["flow"] == "abc":
            if old["mapped"] != new["mapped"]:
                raise ValueError("changed ABC baseline")
            continue
        if new["area"] > old["area"] or (old["delay_ns"] <= 1 < new["delay_ns"]):
            raise ValueError(f"regression: {new['family']} {new['width']} {new['flow']}")
        if new["flow"] == "auto":
            if new["delay_ns"] > 1 or new["native_ns"] > 1:
                raise ValueError("missed setup")
            automatic.append((old, new))
    return automatic


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="P5 release binary")
    parser.add_argument("carry", type=Path, help="P6 qor.py --carry directory")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    report = json.loads((args.carry / "report.json").read_text())
    pairs = compare(report)
    lib = (args.carry / "cells.lib").resolve()
    baseline = args.baseline.resolve()
    report["p5"] = run.digest(baseline)
    if (report["p5"] != archive("runtime-reference.json")["p5"]
            or run.digest(lib) != report["liberty"] or run.digest(qor.CLI) != report["cli"]):
        parser.error("binary or library digest mismatch")
    args.output.mkdir(parents=True)
    (args.output / "cells.lib").symlink_to(lib)
    samples = report["paired"] = {}
    for i, (old, new) in enumerate(pairs):
        case = f"{old['family']}-{old['width']}"
        sample = samples[case] = {}
        modes = [("p5", baseline, old), ("p6", qor.CLI, new)]
        for name, cli, ref in reversed(modes) if i % 2 else modes:
            sample[name], _ = runtime.measure(args.output / f"{case}-{name}", cli, 3, ref)
        print(case, sample, flush=True)
    for field in ("synthesis_ms", "peak_rss_kib"):
        print(field, median(s["p6"][field]/s["p5"][field] for s in samples.values()))
    (args.output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main()
