"""Separate process throughput from the single Ibex latency experiment."""
import argparse
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import qor
from batch import run, CLI, save
from measure import digest


def measure(out, lib, cli):
    if digest(lib) != qor.LIB_HASH:
        raise ValueError("use the pinned Nangate library")
    out.mkdir(parents=True)
    shutil.copyfile(lib, out/"cells.lib")
    script = qor.carry_flows()["hybrid"][-1]
    cases = []
    for family in ("alu", "add"):
        for width in (48, 40, 32, 24):
            work = out/f"{family}-{width}"
            work.mkdir()
            qor.prepare(work, family, width)
            cases.append(dict(cwd=work.name, script=script))
    save(out/"manifest.json", cases)
    builds = [dict(cwd=out/c["cwd"], script=c["script"]) for c in cases]
    data = dict(cli=digest(cli), library=qor.LIB_HASH, script=script,
                order=[c["cwd"] for c in cases], samples=[])
    reference = None
    for i, jobs in enumerate((1, 1, 1, 2, 4, 4, 2, 1, 2, 1, 4)):
        state = None if i == 0 else "miss" if i == 1 else "hit"
        if i:
            for build in builds:
                (build["cwd"]/"mapped.v").unlink()
        sample = run(builds, out/f"round-{i}", jobs, 256, 64, out/"cache" if state else None, cli)
        actual = [(r["hashes"], r["queries"]) for r in sample["results"]]
        if reference is None:
            reference = actual
        markers = ["cover.cache."+state] if state else []
        if reference != actual or any(r["cache"] != markers for r in sample["results"]):
            raise ValueError(f"round {i} changed verified outputs, queries or cache state")
        data["samples"].append(sample)
        save(out/"throughput.json", data)
        print(i, state, jobs, round(sample["designs_per_s"], 3), flush=True)
    if digest(cli) != data["cli"]:
        raise ValueError("executable changed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("library", type=Path)
    parser.add_argument("--cli", type=Path, default=CLI)
    args = parser.parse_args()
    measure(args.out.resolve(), args.library, args.cli.resolve())
