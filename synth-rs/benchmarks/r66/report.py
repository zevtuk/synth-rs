"""Check paired samples and rebuild the R66 report from logs or a portable archive."""
import argparse
from collections import Counter
import gzip
import hashlib
import json
from pathlib import Path
from statistics import median

from spans import analyze, parse


def read(path):
    return json.loads(path.read_text())


def collect(folder):
    host = read(folder / "host.json")
    data = dict(version=1, host=host, environment=read(folder / "environment.json"), cases={})
    for path in sorted(folder.glob("*/inputs.json")):
        case = path.parent
        inputs = read(path)
        for name, sha in inputs["files"].items():
            if hashlib.sha256((case / name).read_bytes()).hexdigest() != sha:
                raise ValueError(f"changed input {case}/{name}")
        samples = {}
        logs = case / "logs"
        stdout = (logs / "0-1-plain.stdout").read_text()
        first = read(logs / "0-1-plain.json")["hashes"]
        for name, sha in first.items():
            if name != "stdout" and hashlib.sha256((case / name).read_bytes()).hexdigest() != sha:
                raise ValueError(f"changed export {case}/{name}")
        for record in sorted(logs.glob("*.json")):
            sample = read(record)
            if record.with_suffix(".stdout").read_text() != stdout:
                raise ValueError(f"changed stdout for {record}")
            sample["trace"] = record.with_suffix(".stderr").read_text()
            samples[record.stem] = sample
        data["cases"][case.name] = dict(inputs=inputs, samples=samples, stdout=stdout,
                                        qualification=read(folder / "qualification" / (case.name + ".json")))
    if not data["cases"]:
        raise ValueError("empty benchmark directory")
    return data


def spread(values):
    v = list(values)
    return [round(x, 6) for x in (min(v), median(v), max(v))]


def profile(sample, flow):
    spans = parse(sample["trace"])
    dag = analyze(spans, sample["wall_ns"])
    expected = [c.split()[0] for c in flow.split(";") if c.strip()]
    if [(c["index"], c["name"]) for c in dag["commands"]] != list(enumerate(expected, 1)):
        raise ValueError("missing or reordered CLI commands")
    durations = Counter()
    for c in dag["commands"]:
        durations[c["name"]] += c["ns"]
    dag["command_ns"] = durations
    exports = [c["ns"] for c in dag["commands"] if c["name"] == "write_verilog"]
    dag["intermediate_ns"] = sum(exports[:-1])
    dag["batch_ns"] = sum(s.duration for s in spans if s.name == "batch")
    dag["join_ns"] = sum(b["join_ns"] for b in dag["batches"])
    dag["finish_gap_ns"] = sum(sum(b["finish_gap_ns"]) for b in dag["batches"])
    dag["lift_sat_ns"] = sum(s.sat_ns for s in spans if s.name == "proof.lift")
    # R64's initial cover and recovery trial use immutable inputs. Each
    # trial starts at materialization and runs through its own mapped proof.
    trials = []
    for mapping in (s for s in spans if s.name == "mapping"):
        stages = [s for s in spans if s.parent == mapping.id and s.name in ("cover.build", "proof.mapped")]
        if [s.name for s in stages] == ["cover.build", "proof.mapped"] * 2:
            trials.append([stages[i+1].end - stages[i].start for i in (0, 2)])
    dag["cover_pair_ns"] = sum(sum(t) for t in trials)
    dag["ideal_pair_saving_ns"] = sum(min(t) for t in trials)
    return dag


def summarize(case, repeats, dump=None):
    samples = case["samples"]
    ref = samples["0-1-plain"]["hashes"]
    if ("active mapped proof Equivalent (UNSAT)" not in case["stdout"] or
            hashlib.sha256(case["stdout"].encode()).hexdigest() != ref["stdout"]):
        raise ValueError("missing or changed proof log")
    row = dict(prepare_s=case["inputs"]["prepare_ns"]/1e9, qualification=case["qualification"],
               variants={})
    scripts = case["inputs"]["scripts"]
    if len(samples) != len(scripts)*(2*repeats+1):
        raise ValueError("unexpected sample count")
    counters = None
    for jobs, flow in scripts.items():
        def sample(i, mode):
            key = f"{i}-{jobs}-{mode}"
            entry = samples[key]
            if entry["wall_ns"] <= 0 or entry["rss_kib"] <= 0:
                raise ValueError(f"missing resource measurements at {key}")
            if entry["hashes"] != ref or bool(entry["trace"]) != (mode == "trace"):
                raise ValueError(f"changed artifact, proof or diagnostics at {key}")
            return entry

        warm = sample(0, "plain")
        plain = [sample(i, "plain") for i in range(1, repeats+1)]
        traced = [sample(i, "trace") for i in range(1, repeats+1)]
        dags = [profile(s, flow) for s in traced]
        for i, dag in enumerate(dags, 1):
            stable = {k: v for k, v in dag["counters"].items() if k != "sat_ns"}
            if counters is not None and counters != stable:
                raise ValueError("proof work changed")
            counters = stable
            if dump:
                dump.mkdir(parents=True, exist_ok=True)
                (dump / f"{i}-{jobs}.json").write_text(json.dumps(dag, indent=2)+"\n")

        def grouped(field):
            names = sorted(set().union(*(d[field] for d in dags)))
            return {n: round(median(d[field].get(n, 0) for d in dags)/1e9, 6) for n in names}

        def elapsed(field):
            return spread(d[field]/1e9 for d in dags)

        row["variants"][jobs] = dict(
            warmup_s=warm["wall_ns"]/1e9,
            wall_s=spread(s["wall_ns"]/1e9 for s in plain),
            cpu_s=spread(s["user_s"]+s["system_s"] for s in plain),
            peak_mib=spread(s["rss_kib"]/1024 for s in plain),
            minor_faults=spread(s["minor_faults"] for s in plain),
            traced_s=spread(s["wall_ns"]/1e9 for s in traced),
            overhead_pct=spread(100*(b["wall_ns"]/a["wall_ns"]-1) for a, b in zip(plain, traced)),
            outside_s=elapsed("outside_ns"), chain_s=elapsed("trace_ns"),
            critical_s=grouped("critical_ns"), commands_s=grouped("command_ns"),
            sat_work_s=spread(d["counters"]["sat_ns"]/1e9 for d in dags),
            intermediate_s=elapsed("intermediate_ns"),
            lift_sat_s=elapsed("lift_sat_ns"), batches_s=elapsed("batch_ns"),
            blocked_join_s=elapsed("join_ns"), worker_finish_gap_s=elapsed("finish_gap_ns"),
            cover_pair_s=elapsed("cover_pair_ns"), ideal_pair_saving_s=elapsed("ideal_pair_saving_ns"))
    row["proof"] = counters
    if "3" in scripts:
        row["speedup"] = spread(samples[f"{i}-1-plain"]["wall_ns"]/samples[f"{i}-3-plain"]["wall_ns"]
                                for i in range(1, repeats+1))
    return row


def report(data, output, dump=False):
    if data["version"] != 1:
        raise ValueError("unknown archive format")
    rows = {name: summarize(case, data["host"]["repeats"], output / name if dump else None)
            for name, case in sorted(data["cases"].items())}
    result = dict(version=1, repeats=data["host"]["repeats"], spread=["min", "median", "max"], cases=rows)
    (output / "reference.json").write_text(json.dumps(result, indent=2, sort_keys=True)+"\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, help="measured folder or samples.json.gz")
    parser.add_argument("output", type=Path)
    parser.add_argument("--dags", action="store_true", help="also emit per-run task graphs")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    if args.input.is_dir():
        data = collect(args.input)
        report(data, args.output, args.dags)
        raw = json.dumps(data, sort_keys=True, separators=(",", ":")).encode()
        (args.output / "samples.json.gz").write_bytes(gzip.compress(raw, mtime=0))
    else:
        report(json.loads(gzip.decompress(args.input.read_bytes())), args.output, args.dags)


if __name__ == "__main__":
    main()
