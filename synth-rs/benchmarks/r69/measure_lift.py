"""Compare R68 serial against R69 serial and bounded proof preparation."""
import argparse
import gzip
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from measure import CLI, digest, environment, launch, prepare, save

CASES = ("add-32", "alu-32", "add-128", "alu-128", "default", "icache")
FLAGS = {"original": [], "serial": [], "parallel": ["--proof-jobs", "4", "--memory-mib", "64"]}


def measure(folder, original, library):
    folder.mkdir()
    scripts, outputs = prepare(folder, folder.name, library)
    inputs = {p.name:digest(p) for p in folder.iterdir() if p.is_file()}
    records = []
    for i, order in enumerate(itertools.permutations(FLAGS)):
        for mode in order:
            binary = original if mode == "original" else CLI
            stem = folder / f"{i}-{mode}"
            sample = launch(folder, scripts["1"], i == 0, stem, outputs,
                            binary=binary, flags=FLAGS[mode])
            if records and records[0]["hashes"] != sample["hashes"]:
                raise ValueError(f"proof log or export changed at {stem}")
            sample.update(mode=mode, round=i, trace=stem.with_suffix(".stderr").read_text())
            records.append(sample)
            print(folder.name, i, mode, round(sample["wall_ns"]/1e9, 3), flush=True)
    data = dict(inputs=inputs, command=scripts["1"], samples=records)
    (folder.parent / (folder.name + ".json.gz")).write_bytes(
        gzip.compress(json.dumps(data).encode(), mtime=0))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--original", type=Path, required=True, help="saved R68 release executable")
    parser.add_argument("--out", type=Path, default=Path("build/r69"))
    parser.add_argument("--lib", type=Path, required=True)
    args = parser.parse_args()
    dest = args.out.resolve()
    original = args.original.resolve()
    if digest(original) == digest(CLI):
        parser.error("expected a distinct pre-R69 executable")
    dest.mkdir(parents=True)
    host = dict(original=digest(original), optimized=digest(CLI), environment=environment(),
                flags=FLAGS, library=digest(args.lib), affinity=sorted(os.sched_getaffinity(0)),
                cpu=subprocess.check_output(["lscpu"], text=True))
    save(dest / "host.json", host)
    for name in CASES:
        measure(dest / name, original, args.lib)
    if host["original"] != digest(original) or host["optimized"] != digest(CLI):
        raise ValueError("executable changed")


if __name__ == "__main__":
    main()
