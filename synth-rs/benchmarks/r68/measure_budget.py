"""Linux R68 scaling study using the R66 P5 preparation and process clocks."""
import argparse
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from measure import CLI, digest, environment, launch, prepare, save
from spans import parse

CASES = ("add-32", "alu-32", "add-128", "alu-128")


def topology():
    affinity = os.sched_getaffinity(0)
    cpu = subprocess.check_output(["lscpu", "-p=cpu,core,socket"], text=True)
    cores = {(socket, core) for line in cpu.splitlines() if not line.startswith("#")
             for thread, core, socket in [line.split(",")] if int(thread) in affinity}
    return dict(physical=len(cores), affinity=sorted(affinity),
                cpu=subprocess.check_output(["lscpu"], text=True))


def measure(work, library, jobs):
    work.mkdir()
    scripts, outputs = prepare(work, work.name, library)
    files = {p.name:digest(p) for p in work.iterdir() if p.is_file()}
    commands = {str(n):scripts["1"].replace("-jobs 1", f"-jobs {n}") for n in jobs}
    samples = []
    hashes = None

    def run(i, key, traced):
        nonlocal hashes
        stem = work / f"{i}-{key}-{'trace' if traced else 'plain'}"
        sample = launch(work, commands[key], traced, stem, outputs)
        if hashes is None:
            hashes = sample["hashes"]
        if sample["hashes"] != hashes:
            raise ValueError(f"proof log or export changed at {stem}")
        sample.update(round=i, variant=key, trace=stem.with_suffix(".stderr").read_text())
        samples.append(sample)
        print(work.name, stem.name, round(sample["wall_ns"]/1e9, 3), flush=True)

    for i in range(6):
        modes = [(key, traced) for traced in (False, True) for key in commands if i or not traced]
        for key, traced in (reversed(modes) if i % 2 == 0 and i else modes):
            run(i, key, traced)
    # Two additional traced probes check pressure independently of scaling.
    reservation, = [s.size for s in parse(samples[-1]["trace"]) if s.name == "budget.trial_mib"]
    for key, limit in (("fallback", 1), ("two_slots", 2*reservation)):
        commands[key] = commands["4"].replace("-jobs 4", f"-jobs 4 -memory-mib {limit}")
        run(0, key, True)
    data = dict(inputs=files, commands=commands, samples=samples)
    (work.parent / (work.name+".json.gz")).write_bytes(gzip.compress(json.dumps(data).encode(), mtime=0))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lib", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=Path("build/r68"))
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True)
    host = topology()
    jobs = sorted({1, 2, 4, host["physical"]})
    host.update(jobs=jobs, binary=digest(CLI), library=digest(args.lib), environment=environment())
    save(out / "host.json", host)
    for name in CASES:
        measure(out / name, args.lib, jobs)
    if digest(CLI) != host["binary"]:
        raise ValueError("CLI changed during the study")


if __name__ == "__main__":
    main()
