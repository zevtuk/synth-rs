#!/usr/bin/env python3
"""M10–11: run the release CLI serially and check the RTL and mapped outputs."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

import profiling

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "benchmarks/cases.json"
EXTRA = {"tag_match": (4, 8, 16, 64), "masked_bank": (8, 32, 64)}
FLOW = ("read_liberty ../educational.lib; read_verilog input.sv; synth; bitblast; "
        "const_prop; dce; hashing; aig; balance; rewrite; sweep; techmap 4; "
        "stat; equiv; write_verilog mapped.v")
STAGES = "bitblast const_prop dce hashing aig balance rewrite sweep cover techmap equiv".split()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def cases(extended=False):
    result = {}
    entries = json.loads(MANIFEST.read_text())
    if extended:
        entries.extend(dict(top=top, rtl=f"benchmarks/{top}.sv", bench=f"benchmarks/tb_{top}.sv",
                            widths=widths) for top, widths in EXTRA.items())
    for entry in entries:
        top = entry["top"]
        for width in entry.get("widths", [None]):
            name = top if width is None else f"{top}_{width}"
            if not re.fullmatch(r"[a-z][a-z_0-9]*", name) or name in result:
                raise ValueError(f"invalid or duplicate case {name!r}")
            result[name] = (entry, width)
    return result


def specialize(source, width):
    if width is None:
        return source
    marker = "parameter W = 8"
    if source.count(marker + ")") != 1 or type(width) is not int or width < 1:
        raise ValueError("expected one W parameter and a positive integer width")
    return source.replace(marker + ")", f"parameter W = {width})")


def metrics(log, top):
    stages = (["memory"] if top == "memory" else []) + STAGES
    found = re.findall(r"^(\w+): .*proof Equivalent \(UNSAT\)$", log, re.M)
    if found != stages or "equiv: bitblast -> active mapped proof Equivalent (UNSAT)" not in log.splitlines():
        raise ValueError(f"unexpected proof chain {found}")

    def capture(pattern):
        match = re.search(pattern, log, re.M)
        if not match:
            raise ValueError(f"missing measurement: {pattern}")
        return match.groups()

    words, = capture(rf"^top: {top} .*word cells: (\d+) ")
    bits, = capture(r"^bitblast: .* -> bit cells (\d+) ")
    ands, depth = capture(r"^sweep: .* ANDs \d+ -> (\d+) .* depth \d+ -> (\d+) ")
    cells, ffs, area = capture(
        r"^techmap: library educational instances (\d+) bits \d+ registers (\d+) area (\S+) proof ")
    searches = re.findall(r"^  search: decisions (\d+)/\d+ conflicts (\d+)/", log, re.M)
    if len(searches) != len(stages) or not math.isfinite(float(area)) or float(area) < 0:
        raise ValueError("invalid area or proof statistics")
    local = re.findall(r"^(?:rewrite|sweep): .* local decisions (\d+) ", log, re.M)
    if len(local) != 2:
        raise ValueError("missing local proof statistics")
    return dict(word_cells=int(words), bit_cells=int(bits), aig_ands=int(ands),
                aig_depth=int(depth), instances=int(cells), registers=int(ffs),
                area=float(area), proofs=len(stages),
                stage_decisions=sum(int(d) for d, _ in searches),
                local_decisions=sum(map(int, local)),
                stage_conflicts=sum(int(c) for _, c in searches))


def run(directory, name, cmd, timeout):
    # A process group timeout also covers children of time and iverilog.
    with (directory / name).open("wb") as out:
        start = time.perf_counter_ns()
        proc = subprocess.run(["timeout", "-k", "2", str(timeout), *cmd],
                              cwd=directory, stdout=out, stderr=subprocess.STDOUT)
        elapsed = (time.perf_counter_ns() - start) / 1e6
    if proc.returncode:
        reason = "timeout" if proc.returncode == 124 else f"exit {proc.returncode}"
        raise ValueError(f"{name}: {reason}")
    return round(elapsed, 3)


def simulate(directory, top, width, mapped, timeout):
    tag = "mapped" if mapped else "rtl"
    sources = ["mapped.v", "../educational.v"] if mapped else ["input.sv"]
    params = [] if width is None else [f"-Ptb_{top}.W={width}"]
    run(directory, tag + ".compile.log",
        ["iverilog", "-g2012", "-gstrict-expr-width", "-s", f"tb_{top}",
         *params, "-o", tag + ".sim", *sources, "bench.sv"], timeout)
    run(directory, tag + ".log", ["vvp", "-N", tag + ".sim"], timeout)
    text = (directory / (tag + ".log")).read_text()
    expected = f"PASS: {top} " + (f"W={width} " if width is not None else "")
    if not text.startswith(expected) or len(text.splitlines()) != 1:
        raise ValueError(f"missing or unexpected {tag} simulation verdict")
    return text


def measure(directory, entry, width, binary, args, row):
    directory.mkdir()
    top = entry["top"]
    rtl = directory / "input.sv"
    rtl.write_text(specialize((ROOT / entry["rtl"]).read_text(), width))
    bench = directory / "bench.sv"
    shutil.copyfile(ROOT / entry["bench"], bench)
    row.update(rtl_sha256=digest(rtl), bench_sha256=digest(bench))
    reference = simulate(directory, top, width, False, args.timeout)
    mapped = directory / "mapped.v"
    trials = []
    flags = ["--profile"] if args.profile else []
    samples = []
    row["samples"] = samples
    for i in range(args.repeats):
        # A failed command cannot inherit a previous trial's output.
        mapped.unlink(missing_ok=True)
        log = f"synth-{i}.log"
        rss = f"rss-{i}.txt"
        ms = run(directory, log, ["/usr/bin/time", "-f", "%M", "-o", rss,
                                  str(binary), *flags, "-p", FLOW], args.timeout)
        text = (directory / log).read_text()
        measurements = metrics(text, top)
        if args.profile:
            passes = profiling.parse(text, FLOW)
            profiling.validate(text, passes, (["memory"] if top == "memory" else []) + STAGES)
            trials.append(passes)
        measurements["mapped_sha256"] = digest(mapped)
        if i == 0:
            first = measurements
        elif first != measurements:
            raise ValueError(f"trial {i} changed netlist or metrics")
        peak = int((directory / rss).read_text())
        if peak <= 0:
            raise ValueError("missing peak RSS")
        samples.append(dict(wall_ms=ms, rss_kib=peak))

    if args.profile:
        row["profile"] = profiling.summarize(trials)
    if simulate(directory, top, width, True, args.timeout) != reference:
        raise ValueError("mapped simulation differs from RTL")
    row.update(first, verdict=reference.strip(),
               median_ms=statistics.median(s["wall_ms"] for s in samples),
               peak_kib=max(s["rss_kib"] for s in samples), status="pass")


def output(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, text=True, stderr=subprocess.STDOUT).strip()


def main():
    suite = cases(extended=True)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--extended", action="store_true", help="include tag and masked bank cases")
    parser.add_argument("--case", choices=suite, action="append", help="repeat to select cases")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--timeout", type=int, default=60, help="seconds per command")
    parser.add_argument("--profile", action="store_true", help="measure command and SAT query times")
    args = parser.parse_args()
    if not args.extended and not args.case:
        suite = cases()
    if args.repeats < 1 or args.timeout < 1:
        parser.error("repeats and timeout must be positive")
    if platform.system() != "Linux":
        parser.error("requires Linux and GNU time for peak RSS in KiB")
    os.environ["LC_ALL"] = "C"
    for tool in ("cargo", "rustc", "git", "/usr/bin/time", "timeout", "iverilog", "vvp"):
        if not shutil.which(tool):
            parser.error(f"missing {tool}")
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "synth-rs-cli"],
                   cwd=ROOT, check=True)
    binary = ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "release/synth-rs"
    (ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="m11." if args.extended else "m10.", dir=ROOT / "build"))
    print(f"Artifacts: {work}", flush=True)
    for name in ("educational.lib", "educational.v"):
        shutil.copyfile(ROOT / "examples/techlib" / name, work / name)
    cpu = next((line.partition(":")[2].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                if line.startswith("model name")), platform.machine())
    report = dict(schema=1, cpu=cpu, python=platform.python_version(), revision=output("git", "rev-parse", "HEAD"),
                  compiler_changes=output("git", "status", "--short", "--", "crates", "Cargo.toml", "Cargo.lock"),
                  rustc=output("rustc", "-V"), cargo=output("cargo", "-V"),
                  vvp=output("vvp", "-V").splitlines()[0], iverilog=output("iverilog", "-V").splitlines()[0],
                  system=platform.system(), machine=platform.machine(), kernel=platform.release(),
                  cli_sha256=digest(binary), manifest_sha256=digest(MANIFEST),
                  runner_sha256=digest(Path(__file__)), lib_sha256=digest(work / "educational.lib"),
                  models_sha256=digest(work / "educational.v"), flow=FLOW, repeats=args.repeats,
                  timeout_s=args.timeout, cases={})
    if args.profile:
        report.update(schema=4, profiler_sha256=digest(Path(profiling.__file__)))
    failed = False
    for name in dict.fromkeys(args.case or suite):
        row = report["cases"][name] = {}
        try:
            measure(work / name, *suite[name], binary, args, row)
        except (ValueError, OSError) as exc:
            row.update(status="fail", error=str(exc))
            print(f"{name}: FAIL {exc}", flush=True)
            failed = True
        else:
            print(f"{name}: PASS {row['median_ms']:.3f} ms {row['peak_kib']} KiB "
                  f"{row['instances']} cells area {row['area']}", flush=True)
        (work / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
