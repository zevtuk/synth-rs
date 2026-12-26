#!/usr/bin/env python3
"""Replay M10 tag inputs through isolated lowering and complete mapping."""

import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

import profiling
import run

EVIDENCE = run.ROOT.parent / "docs/synth-rs/m10"
FLOW = "read_verilog input.sv; synth; bitblast; stat; write_verilog bits.v"
WIDTHS = (4, 8, 16, 64)
TIMEOUT = 60


def fingerprint(log, index):
    """Compare the complete first search, ignoring only timing and command index."""
    rows = []
    for kind in ("M10_SAT", "M10_PROP"):
        matches = [line.split() for line in log.splitlines() if line.startswith(f"{kind} {index} ")]
        size = 18 if kind == "M10_SAT" else 17
        if len(matches) != 1 or len(matches[0]) != size or matches[0][2] != "1":
            raise ValueError(f"expected exactly one {kind} record for bitblast")
        fields = matches[0]
        elapsed_index = 4 if kind == "M10_SAT" else 3
        if not all(f.isdecimal() for f in fields[elapsed_index:]):
            raise ValueError(f"invalid {kind} counters")
        del fields[elapsed_index]
        rows.append(fields[2:])
    return rows


def check(log, baseline, code, emitted):
    sat, prop = fingerprint(log, 3)
    if [sat, prop] != fingerprint(baseline, 4):
        raise ValueError("bitblast search differs from the M10 baseline")
    _, outcome, variables, clauses, *numbers = sat
    work = list(map(int, numbers))
    if tuple(work[-3:]) != profiling.LIMITS:
        raise ValueError("changed proof budgets")
    if outcome == "UNSAT":
        if code != 0 or not emitted or not any(
                line.startswith("bitblast: ") and line.endswith("proof Equivalent (UNSAT)")
                for line in log.splitlines()):
            raise ValueError("missing successful bitblast or emitted design")
        profiling.parse(log, FLOW)
        verdict = "equivalent"
    elif outcome == "E_LIMIT":
        reason = baseline.split("SAT unknown: ")[-1].split(" exhausted;")[0]
        if (reason not in ("max_conflicts", "max_learned_literals")
                or code != 1 or emitted or "proof Equivalent" in log or "M10_PASS 4 " in log
                or f"error: E_LIMIT: bitblast verification: SAT unknown: {reason} exhausted;" not in log):
            raise ValueError("expected bitblast budget exhaustion without publication")
        verdict = f"unknown ({reason})"
    else:
        raise ValueError(f"unexpected outcome {outcome}")
    return dict(verdict=verdict, variables=int(variables), clauses=int(clauses),
                **dict(zip(profiling.COUNTERS, work[:-3], strict=True)),
                longer_visits=sum(map(int, prop[-4:])))


def resolved(width, log, mapped, baseline):
    """Same first obligation and limits in isolation and in the full flow."""
    sat, prop = fingerprint(log, 3)
    if [sat, prop] != fingerprint(mapped, 4):
        raise ValueError("isolated and mapped lowering searches differ")
    if sat[1] != "UNSAT" or sat[2:4] != fingerprint(baseline, 4)[0][2:4]:
        raise ValueError("expected UNSAT on the original lowering formula")
    if tuple(map(int, sat[4:6])) != (21 * width + 24, 13 * width + 17):
        raise ValueError("unexpected complementary probe search")
    trace = profiling.parse(log, FLOW)
    profiling.validate(log, trace, ["bitblast"])
    if not any(line.startswith("bitblast: ") and line.endswith("proof Equivalent (UNSAT)")
               for line in log.splitlines()):
        raise ValueError("missing isolated bitblast proof")
    passes = profiling.parse(mapped, run.FLOW)
    profiling.validate(mapped, passes, run.STAGES)
    return dict(verdict="equivalent", variables=int(sat[2]), clauses=int(sat[3]),
                **dict(zip(profiling.COUNTERS, map(int, sat[4:-3]), strict=True)),
                longer_visits=sum(map(int, prop[-4:])), mapping=run.metrics(mapped, "tag_match"))


def main():
    os.environ["LC_ALL"] = "C"
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "synth-rs-cli"],
                   cwd=run.ROOT, check=True)
    binary = run.ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "release/synth-rs"
    (run.ROOT / "build").mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="tag-proof.", dir=run.ROOT / "build"))
    print(f"Artifacts: {root}", flush=True)
    archive = EVIDENCE / "qualification.tar.gz"
    report = dict(revision=run.output("git", "rev-parse", "HEAD"), rustc=run.output("rustc", "-V"),
                  compiler_changes=run.output("git", "status", "--short", "--", "crates"),
                  iverilog=run.output("iverilog", "-V").splitlines()[0],
                  cli_sha256=run.digest(binary), baseline_sha256=run.digest(archive),
                  runner_sha256=run.digest(Path(__file__)), timeout_s=TIMEOUT, flow=FLOW, mapped_flow=run.FLOW, cases={})
    with tarfile.open(archive) as tar:
        for file in ("educational.lib", "educational.v"):
            (root / file).write_bytes(tar.extractfile("./both/" + file).read())
        for width in WIDTHS:
            name = f"tag_match_{width}"
            directory = root / name
            directory.mkdir()
            prefix = f"./both/{name}/"
            for filename in ("input.sv", "bench.sv"):
                (directory / filename).write_bytes(tar.extractfile(prefix + filename).read())
            baseline = tar.extractfile(prefix + "synth-0.log").read().decode()
            rtl = run.simulate(directory, "tag_match", width, False, TIMEOUT)
            for file, flow in (("proof.log", FLOW), ("mapped-proof.log", run.FLOW)):
                run.run(directory, file, [str(binary), "--profile", "-p", flow], TIMEOUT)
            row = resolved(width, (directory / "proof.log").read_text(),
                           (directory / "mapped-proof.log").read_text(), baseline)
            run.run(directory, "bits.compile.log",
                    ["iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb_tag_match",
                     f"-Ptb_tag_match.W={width}", "-o", "bits.sim", "bits.v", "bench.sv"], TIMEOUT)
            run.run(directory, "bits.log", ["vvp", "-N", "bits.sim"], TIMEOUT)
            if ((directory / "bits.log").read_text() != rtl
                    or run.simulate(directory, "tag_match", width, True, TIMEOUT) != rtl):
                raise ValueError(f"{name} simulation mismatch")
            if width in (4, 8) and (directory / "mapped.v").read_bytes() != tar.extractfile(
                    prefix + "mapped.v").read():
                raise ValueError(f"{name} mapping changed")
            row.update(rtl=rtl.strip(), input_sha256=run.digest(directory / "input.sv"),
                       bits_sha256=run.digest(directory / "bits.v"),
                       mapped_sha256=run.digest(directory / "mapped.v"))
            report["cases"][name] = row
            print(name, row["verdict"], flush=True)
            (root / "results.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
