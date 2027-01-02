"""One independent end-to-end qualification per design, outside the paired runs."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
from time import perf_counter_ns

from measure import CASES, CLI, HERE, digest, ibex, save
import qualify as ihp


def qualify(dest, name):
    source = dest / name
    out = dest / "qualification"
    work = out / name
    inputs = json.loads((source / "inputs.json").read_text())
    expected = json.loads((source / "logs/0-1-plain.json").read_text())["hashes"]
    stages = {}
    row = dict(stages_ns=stages)

    def timed(stage, call, *args, **kwargs):
        start = perf_counter_ns()
        result = call(*args, **kwargs)
        stages[stage] = perf_counter_ns() - start
        return result

    start = perf_counter_ns()
    if "-" in name:
        # Give each P5 row its own parent for the relative Liberty path.
        work = out / (name + "-p5") / name
        work.mkdir(parents=True)
        subprocess.run([sys.executable, "-B", HERE / "control.py", work, inputs["scripts"]["1"]],
                       check=True)
        row = json.loads((work / "checks.json").read_text())
    elif name == "core":
        work.mkdir(parents=True)
        sources = timed("unpack", ibex.unpack, work)
        timed("library", ibex.build, work)
        timed("synthesis_and_audit", ibex.qualify_logic, work, sources, ibex.DEFAULT)
        timed("simulation", ibex.simulate_core, work, sources, ibex.run)
    else:
        work.mkdir(parents=True)
        sources, total = timed("prepare_synthesis_and_audit", ihp.synthesize, work, name)
        timed("flatten_and_audit", ihp.audit, work, name, total)
        timed("simulation", ihp.simulate, work, name, sources)
        timed("sta_and_coverage", subprocess.run,
              [sys.executable, "-B", HERE.parent / "r65/run.py", "--input", out,
               "--out", out / "timing", "--top-config", name], check=True)
        timing = out / "timing" / name
        row["sta"] = json.loads((timing / "summary.json").read_text())
        row["constraints"] = digest(timing / "ibex.sdc")
        row["area_um2"] = str(total)
    row["total_ns"] = perf_counter_ns() - start
    for file, sha in {**inputs["files"], **expected}.items():
        if file != "stdout" and digest(work / file) != sha:
            raise ValueError(f"qualification mismatch for {name} {file}")
    save(out / (name + ".json"), row)
    print("PASS", name, round(row["total_ns"]/1e9, 3), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    dest = args.output.resolve()
    if digest(CLI) != json.loads((dest / "host.json").read_text())["binary"]:
        parser.error("measured binary has changed")
    for name in args.case or CASES:
        qualify(dest, name)


if __name__ == "__main__":
    main()
