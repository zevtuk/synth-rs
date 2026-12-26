#!/usr/bin/env python3
"""Reconstruct the M11 comparison directly from archived logs and designs."""

import argparse
import csv
import io
import json
import statistics
import tarfile

from audit import ROOT as M10, check_case, digest, require
import profiling
import qualify
import run

ROOT = M10.parent / "m11"
STREAM = "stream_stage_512"


def read_archive(path):
    files = {}
    with tarfile.open(path) as archive:
        for m in archive:
            if m.isfile():
                key = m.name.removeprefix("./")
                require(key not in files, f"duplicate {key}")
                files[key] = archive.extractfile(m).read()
    return files


def group(files, name):
    prefix = name + "/"
    return {k[len(prefix):]: v for k, v in files.items() if k.startswith(prefix)}


def validate_run(files, profiled):
    report = json.loads(files["results.json"])
    suite = run.cases(extended=True)
    require(report["cases"].keys() == suite.keys() and len(suite) == 16, "suite coverage")
    require(report["schema"] == (4 if profiled else 1) and report["flow"] == run.FLOW
            and report["repeats"] == 3, "measurement contract")
    for name, (entry, width) in suite.items():
        row = report["cases"][name]
        require(("profile" in row) == profiled, name + " profile")
        check_case(files, name, row, 3)
        prefix = f"PASS: {entry['top']} " + (f"W={width} " if width else "")
        require(row["verdict"].startswith(prefix) and len(row["verdict"].splitlines()) == 1,
                name + " verdict")
        for i, sample in enumerate(row["samples"]):
            log = files[f"{name}/synth-{i}.log"]
            require((b"M10_PROP " in log) == profiled, name + " trace")
            require(sample["rss_kib"] > 0 and sample["wall_ms"] > 0, name + " measurement")
    return report


def paired(files, binaries, reference):
    report = json.loads(files["results.json"])
    require(report["case"] == STREAM and report["binaries"] == binaries, "paired binaries")
    order = [(i, j) for i in range(6) for j in (i % 2, 1 - i % 2)]
    require([(r["pair"], r["binary"]) for r in report["samples"]] == order, "paired order")
    for file in ("educational.lib", STREAM + "/input.sv", STREAM + "/mapped.v"):
        require(files[file] == reference[file], "paired " + file)
    for i, j in order:
        key = f"{STREAM}/{i}-{j}"
        require(files[key + ".log"] == reference[STREAM + "/synth-0.log"]
                and int(files[key + ".rss"]) > 0, key)
    require(all(r["wall_ms"] > 0 for r in report["samples"]), "paired timing")
    return [statistics.median(r["wall_ms"] for r in report["samples"] if r["binary"] == j)
            for j in range(2)]


def compare():
    files = read_archive(ROOT / "regression.tar.gz")
    plain, profile = group(files, "plain"), group(files, "profile")
    control = validate_run(plain, False)
    measured = validate_run(profile, True)
    for key in ("cli_sha256", "lib_sha256", "models_sha256", "runner_sha256", "manifest_sha256"):
        require(control[key] == measured[key], key)

    initial = read_archive(M10 / "propagation.tar.gz")
    qualified = group(read_archive(M10 / "qualification.tar.gz"), "both")
    original = json.loads((M10 / "propagation-after-control.json").read_bytes())
    qualification = json.loads((M10 / "qualification.json").read_bytes())
    require(qualification["binaries"]["both"] == original["cli_sha256"], "M10 compiler")
    extra = qualification["cases"]
    resolved = json.loads((ROOT / "resolved.json").read_bytes())
    for file, key in (("educational.lib", "lib_sha256"), ("educational.v", "models_sha256")):
        require(plain[file] == profile[file] == initial["after/" + file] == qualified[file]
                and digest(plain[file]) == control[key], file)

    pairs = {}
    for name, report in (("before", resolved), ("final", control)):
        pairs[name] = paired(group(files, name), [original["cli_sha256"], report["cli_sha256"]], plain)

    rows = []
    for name, (entry, _) in run.cases(extended=True).items():
        new = control["cases"][name]
        prev = original["cases"].get(name)
        source = initial if prev else qualified
        base = ("after/" if prev else "") + name + "/"
        old = prev or extra[name]["both"]
        for f in ("input.sv", "bench.sv", "rtl.log"):
            require(plain[name + "/" + f] == profile[name + "/" + f] == source[base + f], name + f)
        for i in range(3):
            log = plain[f"{name}/synth-{i}.log"]
            detailed = profile[f"{name}/synth-{i}.log"].decode()
            require(log == plain[name + "/synth-0.log"] == qualify.ordinary(detailed).encode(),
                    name + " repeated stage reports")
        mapped = plain[name + "/mapped.v"]
        require(mapped == profile[name + "/mapped.v"], name + " profile mapping")
        if name in resolved["cases"]:
            tag = resolved["cases"][name]
            require(new["mapped_sha256"] == tag["mapped_sha256"]
                    and all(new[k] == v for k, v in tag["mapping"].items()), name + " M11.8")
        old_log = source[base + "synth-0.log"].decode()
        if name in qualify.LIMITS:
            require(qualify.limit_result(old_log, qualify.LIMITS[name]) == old
                    and base + "mapped.v" not in source, name + " baseline limit")
            old_work = {}
        else:
            require(old["status"] == "pass" and mapped == source[base + "mapped.v"]
                    and new["area"] == old["area"], name + " M10 mapping")
            old_work = run.metrics(old_log, entry["top"])
            old_trace = profiling.parse(old_log, run.FLOW)
            current = profiling.parse(detailed, run.FLOW)
            for a, b in zip(old_trace, current, strict=True):
                for x, y in zip(a["queries"], b["queries"], strict=True):
                    fixed = ("variables", "clauses", "outcome")
                    require(all(x[k] == y[k] for k in fixed), name + " query")
                    if (name == "memory" and a["command"] in ("synth", "bitblast")
                            or name.startswith("tag_match_") and a["command"] == "bitblast"):
                        continue
                    ignore = {"ns": 0, "prop_ns": 0}
                    require((x | ignore) == (y | ignore), name + " search drift")
        row = dict(case=name, m10=old.get("exhausted", "pass"), m11=new["status"])
        for key in ("median_ms", "peak_kib", "stage_decisions", "stage_conflicts",
                    "local_decisions", "instances", "area"):
            row["old_" + key] = old.get(key, old_work.get(key))
            row["new_" + key] = new[key]
        rows.append(row)
    out = io.StringIO()
    writer = csv.DictWriter(out, fieldnames=rows[0].keys(), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return out.getvalue(), pairs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", action="store_true", help="print the reconstructed table")
    args = parser.parse_args()
    table, pairs = compare()
    if args.csv:
        print(table, end="")
        return
    require(table == (ROOT / "comparison.csv").read_text(), "comparison table")
    print("Verified 16 cases, 96 synthesis trials, 14 unchanged mappings and 2 resolved limits")
    for name, (old, new) in pairs.items():
        print(f"{STREAM} {name} paired medians {old:.3f} -> {new:.3f} ms")


if __name__ == "__main__":
    main()
