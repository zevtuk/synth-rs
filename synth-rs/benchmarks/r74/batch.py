"""Run independent verified synthesis scripts with one host admission budget."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
from time import perf_counter_ns

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/"r66"))
from measure import CLI, launch, save
from spans import parse


def slots(jobs, memory_mib, reserve_mib, count):
    if min(jobs, memory_mib, reserve_mib, count) < 1 or reserve_mib > memory_mib:
        raise ValueError("need positive limits, at least one design and space for one job")
    return min(jobs, memory_mib // reserve_mib, count)


def outputs(script):
    files = []
    for command in script.split(";"):
        words = command.split()
        if not words:
            continue
        if words[0] in ("techmap", "synth_auto"):
            # synth_auto otherwise defaults to all available CPUs.
            if "-jobs" in words:
                i = words.index("-jobs")
                if words[i+1:i+2] != ["1"]:
                    raise ValueError("nested parallel jobs exceed the batch budget")
            elif words[0] == "synth_auto":
                raise ValueError("use synth_auto -jobs 1 inside a batch")
        if words[0] == "write_verilog":
            name = words[-1]
            if Path(name).name != name or name in (".", ".."):
                raise ValueError("batch exports must be local filenames")
            files.append(name)
    if not files or len(files) != len(set(files)):
        raise ValueError("expected distinct output files for each build")
    return files


def run(cases, out, jobs, memory_mib, reserve_mib, cache=None, cli=CLI):
    lanes = slots(jobs, memory_mib, reserve_mib, len(cases))
    folders = [Path(case["cwd"]).resolve(strict=True) for case in cases]
    if len(set(folders)) != len(folders):
        raise ValueError("each job requires a separate working directory")
    exports = [outputs(case["script"]) for case in cases]
    for folder, files in zip(folders, exports):
        if any((folder/name).exists() or (folder/name).is_symlink() for name in files):
            raise ValueError(f"output already exists in {folder}")
    out.mkdir(parents=True)
    flags = ["--cover-cache", str(cache.resolve())] if cache else []

    def build(i):
        stem = out/str(i)
        sample = launch(folders[i], cases[i]["script"], True, stem, exports[i],
                        binary=cli, flags=flags)
        spans = parse(stem.with_suffix(".stderr").read_text())
        sample["cache"] = [s.name for s in spans if s.name.startswith("cover.cache.")]
        sample["queries"] = sum(s.queries for s in spans)
        return sample

    start = perf_counter_ns()
    with ThreadPoolExecutor(max_workers=lanes) as pool:
        results = list(pool.map(build, range(len(cases))))
    wall = perf_counter_ns() - start
    # Summing the largest simultaneous reservation count of individual
    # peaks is a conservative bound. The peaks need not overlap.
    upper = sum(sorted((r["rss_kib"] for r in results), reverse=True)[:lanes])
    data = dict(jobs=jobs, slots=lanes, memory_mib=memory_mib, reserve_mib=reserve_mib,
                wall_ns=wall, designs_per_s=len(cases)*1e9/wall,
                child_peak_upper_kib=upper, results=results)
    save(out/"batch.json", data)
    return data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="JSON array with cwd and script per build")
    parser.add_argument("out", type=Path)
    parser.add_argument("--jobs", type=int, required=True)
    parser.add_argument("--memory-mib", type=int, required=True)
    parser.add_argument("--reserve-mib", type=int, required=True)
    parser.add_argument("--cover-cache", type=Path)
    args = parser.parse_args()
    cases = json.loads(args.manifest.read_text())
    for case in cases:
        case["cwd"] = args.manifest.parent/case["cwd"]
    result = run(cases, args.out.resolve(), args.jobs, args.memory_mib, args.reserve_mib,
                 args.cover_cache)
    print(result["slots"], "slots,", round(result["designs_per_s"], 3), "designs/s")
