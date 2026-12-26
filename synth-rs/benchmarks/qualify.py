#!/usr/bin/env python3
"""M10.9–10: compare two isolated changes on workloads outside the tuning suite."""

import io
import itertools
import json
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tarfile
import tempfile
from types import SimpleNamespace

import profiling
import run

EVIDENCE = run.ROOT.parent / "docs/synth-rs/m10"
M10 = "5cd4712d8deba6601a53505f2d775bb11959cf8b"
VARIANTS = ("original", "sweep", "both")
CASES = run.EXTRA
LIMITS = {"tag_match_16": "max_conflicts", "tag_match_64": "max_learned_literals"}
TIMEOUT = 60


def build_variants(work):
    # Keep the same profiling code in all builds. Replace only the algorithm
    # under test in an isolated workspace. Never write into the user's crates.
    src = work / "source"
    # This historical comparison requires the M10 solver layout and policy.
    snapshot = subprocess.check_output(
        ["git", "archive", M10 + ":synth-rs", "crates", "Cargo.toml", "Cargo.lock"],
        cwd=run.ROOT.parent)
    with tarfile.open(fileobj=io.BytesIO(snapshot)) as tar:
        tar.extractall(src, filter="data")
    substitutions = {}
    for archive, relative in (("sweep", "aig/sweep.rs"),
                              ("propagation", "equiv/sat/propagate.rs")):
        path = src / "crates/passes/src" / relative
        with tarfile.open(EVIDENCE / f"{archive}.tar.gz") as tar:
            substitutions[path] = tar.extractfile(f"./before/{path.name}").read(), path.read_bytes()
    binaries = {}
    for variant in VARIANTS:
        for path, (old, current) in substitutions.items():
            optimized = variant == "both" or (variant == "sweep" and path.name == "sweep.rs")
            path.write_bytes(current if optimized else old)
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "synth-rs-cli",
                        "--target-dir", str(src / "target")], cwd=src, check=True)
        binary = work / variant
        shutil.copyfile(src / "target/release/synth-rs", binary)
        binary.chmod(0o755)
        binaries[variant] = binary
    if len({run.digest(b) for b in binaries.values()}) != len(VARIANTS):
        raise ValueError("builds did not produce distinct binaries")
    return binaries


def ordinary(log):
    return "".join(line for line in log.splitlines(True) if not line.startswith("M10_"))


def limit_result(log, expected):
    """Recognize only the two known unknowns. Never count either as a proof."""
    records = [l.split() for l in log.splitlines() if l.startswith("M10_SAT ")]
    if (len(records) != 1 or records[0][:4] != ["M10_SAT", "4", "1", "E_LIMIT"]
            or not re.search(r"^M10_PASS 4 bitblast [0-9]+ error$", log, re.M)
            or f"error: E_LIMIT: bitblast verification: SAT unknown: {expected} exhausted;" not in log
            or "proof Equivalent" in log):
        raise ValueError("unexpected verification failure")
    ns, variables, clauses, *work = map(int, records[0][4:])
    if tuple(work[-3:]) != profiling.LIMITS:
        raise ValueError("changed limits")
    return dict(status="unknown", exhausted=expected, solver_ns=ns, variables=variables,
                clauses=clauses, **dict(zip(profiling.COUNTERS, work[:-3], strict=True)))


def profile_case(directory, binary, top, width):
    entry = dict(top=top, rtl=f"benchmarks/{top}.sv", bench=f"benchmarks/tb_{top}.sv")
    args = SimpleNamespace(timeout=TIMEOUT, repeats=1, profile=True)
    row = {}
    expected = LIMITS.get(directory.name)
    try:
        run.measure(directory, entry, width, binary, args, row)
    except ValueError as exc:
        if (not expected or str(exc) != "synth-0.log: exit 1" or (directory / "mapped.v").exists()):
            raise
        log = (directory / "synth-0.log").read_text()
        return limit_result(log, expected), ordinary(log), None
    if expected:
        raise ValueError("previously blocked workload passed, review the limit baseline")
    log = (directory / "synth-0.log").read_text()
    trace = profiling.parse(log, run.FLOW)
    profiling.validate(log, trace, run.STAGES)
    sweep = next(p for p in trace if p["command"] == "sweep")
    local = sweep["queries"][:len(sweep["queries"]) - 1]
    return dict(status="pass", mapped_sha256=row["mapped_sha256"], verdict=row["verdict"],
                proofs=row["proofs"], instances=row["instances"], area=row["area"],
                queries=sum(len(p["queries"]) for p in trace),
                sweep_candidates=len(local), rejected=sum(q["outcome"] == "SAT" for q in local),
                sweep_variables=sum(q["variables"] for q in local),
                sweep_decisions=sum(q["decisions"] for q in local)), ordinary(log), trace


def compare(results):
    first, sweep, both = (results[v] for v in VARIANTS)
    if first[0]["status"] == "unknown":
        if any((row | {"solver_ns": 0}) != (first[0] | {"solver_ns": 0}) or log != first[1]
               for row, log, _ in results.values()):
            raise ValueError("limit behavior changed")
        return "unknown"
    for row, log, _ in results.values():
        for key in ("status", "verdict", "mapped_sha256"):
            if row[key] != first[0][key]:
                raise ValueError(f"changed {key}")
        if normalize(log) != normalize(first[1]):
            raise ValueError("changed stage report")
    if sweep[:2] != both[:2]:
        raise ValueError("propagation changed sweep results")
    profiling.summarize([sweep[2], both[2]])
    return "pass"


def normalize(text):
    return re.sub(r"^(sweep: .* local decisions )\d+", r"\g<1>", text, flags=re.M)


def measure_case(root, binaries, top, width, case):
    name = f"{top}_{width}"
    results = {}
    for variant, binary in binaries.items():
        results[variant] = profile_case(root / variant / name, binary, top, width)
        case[variant] = results[variant][0]
    status = compare(results)
    if status == "pass":
        # Each binary runs twice in each position.
        for i, order in enumerate(itertools.permutations(VARIANTS)):
            for variant in order:
                directory = root / variant / name
                mapped = directory / "mapped.v"
                mapped.unlink(missing_ok=True)
                log = f"plain-{i}.log"
                rss = f"rss-{i}.txt"
                ms = run.run(directory, log, ["/usr/bin/time", "-f", "%M", "-o", rss,
                                               str(binaries[variant]), "-p", run.FLOW], TIMEOUT)
                row, expected, _ = results[variant]
                if run.digest(mapped) != row["mapped_sha256"] or (directory / log).read_text() != expected:
                    raise ValueError(f"{variant} trial {i} changed mapping or proof report")
                peak = int((directory / rss).read_text())
                if peak <= 0:
                    raise ValueError("invalid RSS")
                row.setdefault("samples", []).append(dict(wall_ms=ms, rss_kib=peak))
        for variant in VARIANTS:
            row = case[variant]
            row["median_ms"] = statistics.median(s["wall_ms"] for s in row["samples"])
            row["peak_kib"] = max(s["rss_kib"] for s in row["samples"])
    case["status"] = status


def evaluate(work, binaries):
    root = work / "evidence"
    root.mkdir()
    for variant in VARIANTS:
        (root / variant).mkdir()
        for f in ("educational.v", "educational.lib"):
            shutil.copyfile(run.ROOT / "examples/techlib" / f, root / variant / f)
    files = [Path(__file__), Path(run.__file__), Path(profiling.__file__),
             *(EVIDENCE / f"{n}.tar.gz" for n in ("sweep", "propagation"))]
    files.extend((root / "both" / n for n in ("educational.v", "educational.lib")))
    files.extend(run.ROOT / "benchmarks" / f"{prefix}{top}.sv"
                 for top in CASES for prefix in ("", "tb_"))
    report = dict(python=platform.python_version(), revision=M10, rustc=run.output("rustc", "-V"),
                  system=platform.platform(), iverilog=run.output("iverilog", "-V").splitlines()[0],
                  flow=run.FLOW, timeout_s=TIMEOUT, order=list(itertools.permutations(VARIANTS)),
                  sha256={p.name: run.digest(p) for p in files},
                  binaries={k: run.digest(v) for k, v in binaries.items()}, cases={})
    failed = False
    for top, widths in CASES.items():
        for width in widths:
            name = f"{top}_{width}"
            row = report["cases"][name] = {}
            try:
                measure_case(root, binaries, top, width, row)
            except (OSError, ValueError) as exc:
                row.update(status="fail", error=str(exc))
                failed = True
            print(name, row["status"], row.get("error", ""), flush=True)
            (root / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    return int(failed)


def main():
    os.environ["LC_ALL"] = "C"
    (run.ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="qualify.", dir=run.ROOT / "build"))
    print(f"Artifacts: {work}/evidence", flush=True)
    return evaluate(work, build_variants(work))


if __name__ == "__main__":
    sys.exit(main())
