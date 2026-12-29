"""P7 paired measurements for the four ALUs eligible for arithmetic sharing."""
import argparse
import json
from pathlib import Path

import qor
from recovery import archive
import run
import runtime


def compare(report):
    baseline = archive("group-recovery-reference.json")
    for key in ("liberty", "sta", "yosys", "abc", "iverilog"):
        if report[key] != baseline[key]:
            raise ValueError(f"changed evaluator: {key}")
    pairs = []
    for old, new in zip(baseline["rows"], report["rows"], strict=True):
        if any(old[k] != new[k] for k in ("family", "width", "flow", "rtl", "vectors")):
            raise ValueError("changed fixture")
        if new["status"] != "ok" or new["proof"] != "equivalent":
            raise ValueError("unverified mapping")
        if new["flow"] != "auto" or new["family"] != "alu":
            if old["mapped"] != new["mapped"]:
                raise ValueError("unexpected change outside shared ALUs")
            continue
        if (new["selected"] != "shared" or new["area"] >= old["area"]
                or max(new["native_ns"], new["delay_ns"]) > 1):
            raise ValueError("shared candidate did not reduce area and meet setup")
        if any(new["candidates"].get(k) != v for k, v in old["candidates"].items()):
            raise ValueError("changed original candidate")
        pairs.append((old, new))
    return pairs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="P6 release executable")
    parser.add_argument("carry", type=Path, help="P7 qor.py --carry output")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    report = json.loads((args.carry / "report.json").read_text())
    pairs = compare(report)
    lib = (args.carry / "cells.lib").resolve()
    baseline = args.baseline.resolve()
    report["p6"] = run.digest(baseline)
    if (report["p6"] != archive("group-recovery-reference.json")["cli"]
            or run.digest(lib) != report["liberty"] or run.digest(qor.CLI) != report["cli"]):
        parser.error("binary or library digest mismatch")
    args.output.mkdir(parents=True)
    (args.output / "cells.lib").symlink_to(lib)
    samples = report["paired"] = {}
    for i, (old, new) in enumerate(pairs):
        case = f"alu-{new['width']}"
        sample = samples[case] = {}
        modes = [("p6", baseline, old), ("p7", qor.CLI, new)]
        for name, cli, ref in reversed(modes) if i % 2 else modes:
            sample[name], _ = runtime.measure(args.output / f"{case}-{name}", cli, 4, ref)
        print(case, sample, flush=True)
    (args.output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main()
