"""Compare P2, incremental screening and full trial audit on verified carry cases."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess

import qor
import run


def measure(folder, cli, audit, reference):
    folder.mkdir()
    qor.prepare(folder, reference["family"], reference["width"])
    if run.digest(folder / "rtl.sv") != reference["rtl"]:
        raise ValueError("RTL differs from P2")
    env = os.environ.copy()
    env.pop("SYNTH_RS_CHECK_INCREMENTAL", None)
    if audit:
        env["SYNTH_RS_CHECK_INCREMENTAL"] = "1"
    script = qor.carry_flows()["hybrid"][-1]
    with (folder / "log").open("w") as log:
        subprocess.run([cli, "--profile", "-p", script], cwd=folder, env=env, timeout=180,
                       stdout=log, stderr=subprocess.STDOUT, check=True)
    log = (folder / "log").read_text()
    mapped = run.digest(folder / "mapped.v")
    if mapped != reference["mapped"] or "active mapped proof Equivalent (UNSAT)" not in log:
        raise ValueError(f"{folder}: changed or unverified mapping")
    passes = re.findall(r"^M10_PASS \d+ (\w+) (\d+) ok$", log, re.M)
    times = {name: int(ns) for name, ns in passes}
    search = re.search(r"timing search: k 4 trials (\d+) unavailable (\d+) changes (\d+) truncated (\w+)", log)
    inc = re.search(r"incremental timing: screened (\d+) avoided (\d+)", log)
    return dict(mapped=mapped, trials=int(search[1]), unavailable=int(search[2]),
                changes=int(search[3]), truncated=search[4] == "true",
                screened=int(inc[1]) if inc else 0, avoided=int(inc[2]) if inc else 0,
                techmap_ns=times["techmap"], commands_ns=sum(times.values()))


def compare(out, baseline, ref):
    name = f"{ref['family']}-{ref['width']}"
    row = dict(case=name, baseline=[], incremental=[])
    for i, order in enumerate([("baseline", "incremental"), ("incremental", "baseline")]):
        for mode in order:
            cli = baseline if mode == "baseline" else qor.CLI
            row[mode].append(measure(out / f"{name}-{mode}-{i}", cli, False, ref))
    row["audit"] = measure(out / f"{name}-audit", qor.CLI, True, ref)
    print(name, flush=True)
    return row


def summarize(rows):
    totals = dict(trials=0, screened=0, avoided=0)
    for row in rows:
        audit = row["audit"]
        if not audit["screened"] or audit["avoided"]:
            raise ValueError("audit must rebuild every trial")
        for result in row["baseline"] + row["incremental"]:
            for key in ("mapped", "trials", "changes", "unavailable", "truncated"):
                if result[key] != audit[key]:
                    raise ValueError(f"{row['case']}: {key} differs")
        for result in row["incremental"]:
            if not 0 < result["avoided"] <= result["screened"] == audit["screened"] <= audit["trials"]:
                raise ValueError("invalid screening counts")
        for key in totals:
            totals[key] += row["incremental"][0][key]
    for metric in ("techmap_ns", "commands_ns"):
        def elapsed(row, mode):
            return median(r[metric] for r in row[mode])
        totals[metric + "_speedup"] = median(elapsed(r, "baseline") / elapsed(r, "incremental") for r in rows)
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("liberty", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    if run.digest(args.liberty) != qor.LIB_HASH:
        parser.error("expected the pinned Nangate library")
    out = args.output.resolve()
    out.mkdir(parents=True)
    (out / "cells.lib").symlink_to(args.liberty.resolve())
    archive = json.loads(Path(__file__).with_name("carry-reference.json").read_text())
    refs = [r for r in archive["rows"] if r["flow"] == "hybrid" and r["status"] == "ok"]
    with ThreadPoolExecutor(args.jobs) as pool:
        rows = list(pool.map(lambda ref: compare(out, args.baseline.resolve(), ref), refs))
    report = dict(baseline=run.digest(args.baseline), cli=run.digest(qor.CLI),
                  liberty=qor.LIB_HASH, jobs=args.jobs, rows=rows, summary=summarize(rows))
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(report["summary"])


if __name__ == "__main__":
    main()
