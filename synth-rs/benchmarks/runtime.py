"""P5 paired wall time and peak RSS with P4 netlist and proof checks."""
import argparse
import json
from pathlib import Path
from statistics import median

import qor
import run


def validate(reference, replay):
    for key in ("liberty", "sta", "yosys"):
        if replay[key] != reference[key]:
            raise ValueError(f"changed evaluator: {key}")

    def results(report):
        return [{k: v for k, v in row.items() if k not in ("synthesis_ms", "peak_rss_kib")}
                for row in report["rows"]]

    if results(reference) != results(replay):
        raise ValueError("carry suite differs from P4")


def measure(folder, cli, jobs, ref):
    folder.mkdir()
    qor.prepare(folder, ref["family"], ref["width"])
    if run.digest(folder / "rtl.sv") != ref["rtl"]:
        raise ValueError("RTL differs from P4")
    script = qor.carry_flows()["auto"][-1]
    if jobs:
        script = script.replace("synth_auto", f"synth_auto -jobs {jobs}")
    sample = {}
    log = qor.invoke(folder, "synthesis", [str(cli), "-p", script], 180, sample)
    if (run.digest(folder / "mapped.v") != ref["mapped"]
            or log.count("active mapped proof Equivalent (UNSAT)") != len(ref["searches"]) + 1):
        raise ValueError(f"{folder}: mapping changed or missing proof")
    return sample, log


def compare(out, baseline, ref):
    case = f"{ref['family']}-{ref['width']}"
    modes = {"p4": (baseline, None), "serial": (qor.CLI, 1), "parallel": (qor.CLI, 3)}
    samples = {name: [] for name in modes}
    for i, order in enumerate((modes, reversed(modes))):
        logs = {}
        for name in order:
            sample, logs[name] = measure(out / f"{case}-{name}-{i}", *modes[name], ref)
            samples[name].append(sample)
        if logs["serial"] != logs["parallel"]:
            raise ValueError(f"{case}: nondeterministic output")
    times = [median(x["synthesis_ms"] for x in group) for group in samples.values()]
    print(case, *map(round, times), flush=True)
    return dict(case=case, mapped=ref["mapped"], samples=samples)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("carry", type=Path, help="fresh qor.py --carry output directory")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    reference = json.loads(Path(__file__).with_name("adaptive-reference.json").read_text())
    replay = json.loads((args.carry / "report.json").read_text())
    validate(reference, replay)
    lib = (args.carry / "cells.lib").resolve()
    if (run.digest(lib) != reference["liberty"] or run.digest(args.baseline) != reference["cli"]
            or run.digest(qor.CLI) != replay["cli"]):
        parser.error("expected the same binaries and Liberty file as the two carry runs")
    args.output.mkdir(parents=True)
    (args.output / "cells.lib").symlink_to(lib)
    rows = [compare(args.output, args.baseline.resolve(), row) for row in reference["rows"]
            if row["flow"] == "auto" and row["width"] <= 128]
    report = dict(p4=reference["cli"], p5=replay["cli"], liberty=reference["liberty"],
                  unchanged_rows=len(replay["rows"]), rows=rows)
    (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
