#!/usr/bin/env python3
"""Check the frozen M10 handoff without running the compiler or extracting files."""

import hashlib
import json
import statistics
import tarfile

import profiling
import qualify
import run

ROOT = qualify.EVIDENCE
ARCHIVES = {
    "evidence": {"": "baseline"},
    "profile": {"": "profile"},
    "sweep": {n: f"sweep-{n}" for n in ("before", "after", "control")},
    "propagation": {n: f"propagation-{n}" for n in
                    ("before", "after", "before-control", "after-control", "paired")},
    "qualification": {"": "qualification"},
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check_case(files, name, row, count):
    top = run.cases(extended=True)[name][0]["top"]
    prefix = name + "/"
    for file, key in (("mapped.v", "mapped_sha256"), ("input.sv", "rtl_sha256"),
                      ("bench.sv", "bench_sha256")):
        require(digest(files[prefix + file]) == row[key], prefix + file)
    for kind in ("rtl", "mapped"):
        require(files[prefix + kind + ".log"].decode().strip() == row["verdict"], prefix + kind)
    trials = []
    for i in range(count):
        log = files[prefix + f"synth-{i}.log"].decode()
        require(all(row[k] == v for k, v in run.metrics(log, top).items()), prefix + "metrics")
        if "M10_PROP " in log:
            trace = profiling.parse(log, run.FLOW)
            profiling.validate(log, trace, (["memory"] if top == "memory" else []) + run.STAGES)
            trials.append(trace)
        rss = int(files[prefix + f"rss-{i}.txt"])
        require(rss == row["samples"][i]["rss_kib"], prefix + "RSS")
    if trials:
        require(len(trials) == count and profiling.summarize(trials) == row["profile"], prefix + "trace")
    samples = row["samples"]
    require(row["status"] == "pass" and len(samples) == count
            and row["median_ms"] == statistics.median(s["wall_ms"] for s in samples)
            and row["peak_kib"] == max(s["rss_kib"] for s in samples), prefix + "samples")


def check_qualification(files, report):
    expected = {f"{top}_{w}" for top, widths in qualify.CASES.items() for w in widths}
    require(report["cases"].keys() == expected, "qualification coverage")
    require(report["flow"] == run.FLOW, "qualification flow")
    for n in ("sweep.tar.gz", "propagation.tar.gz"):
        require(run.digest(ROOT / n) == report["sha256"][n], n)
    for name, case in report["cases"].items():
        results = {}
        top, width = name.rsplit("_", 1)
        for variant in qualify.VARIANTS:
            row = case[variant]
            prefix = f"{variant}/{name}/"
            for filename in ("educational.lib", "educational.v"):
                require(digest(files[f"{variant}/{filename}"]) == report["sha256"][filename], filename)
            require(digest(files[prefix + "bench.sv"]) == report["sha256"][f"tb_{top}.sv"], prefix + "bench")
            source = (run.ROOT / "benchmarks" / f"{top}.sv").read_text()
            require(run.specialize(source, int(width)) == files[prefix + "input.sv"].decode(), prefix + "RTL")
            log = files[prefix + "synth-0.log"].decode()
            require(files[prefix + "rtl.log"].decode().startswith(f"PASS: {top} W={width} "), prefix)
            if name in qualify.LIMITS:
                require(qualify.limit_result(log, qualify.LIMITS[name]) == row
                        and prefix + "mapped.v" not in files, prefix + "unknown")
                trace = None
            else:
                require(row["status"] == "pass" and digest(files[prefix + "mapped.v"]) == row["mapped_sha256"]
                        and files[prefix + "rtl.log"] == files[prefix + "mapped.log"], prefix + "mapping")
                trace = profiling.parse(log, run.FLOW)
                profiling.validate(log, trace, run.STAGES)
                local = next(p["queries"][:-1] for p in trace if p["command"] == "sweep")
                require(row["sweep_decisions"] == sum(q["decisions"] for q in local)
                        and row["sweep_variables"] == sum(q["variables"] for q in local)
                        and row["sweep_candidates"] == len(local)
                        and row["rejected"] == sum(q["outcome"] == "SAT" for q in local)
                        and row["queries"] == sum(len(p["queries"]) for p in trace), prefix + "searches")
                metrics = run.metrics(log, top)
                require(all(metrics[k] == row[k] for k in ("area", "instances", "proofs")), prefix + "metrics")
                for i in range(6):
                    require(files[prefix + f"plain-{i}.log"].decode() == qualify.ordinary(log)
                            and int(files[prefix + f"rss-{i}.txt"]) == row["samples"][i]["rss_kib"], prefix)
                require(statistics.median(s["wall_ms"] for s in row["samples"]) == row["median_ms"]
                        and max(s["rss_kib"] for s in row["samples"]) == row["peak_kib"], prefix + "samples")
            # Compare deterministic results separately from runtime samples.
            stable = {k: v for k, v in row.items() if k not in ("samples", "median_ms", "peak_kib")}
            results[variant] = stable, qualify.ordinary(log), trace
        require(qualify.compare(results) == case["status"], name)


def main():
    baseline = json.loads((ROOT / "baseline.json").read_text())["cases"]
    for archive, reports in ARCHIVES.items():
        with tarfile.open(ROOT / f"{archive}.tar.gz") as tar:
            contents = {m.name.removeprefix("./"): tar.extractfile(m).read() for m in tar if m.isfile()}
        for directory, name in reports.items():
            prefix = directory + "/" if directory else ""
            files = {k[len(prefix):]: v for k, v in contents.items() if k.startswith(prefix)}
            data = (ROOT / f"{name}.json").read_bytes()
            require(files["results.json"] == data, name + " summary")
            report = json.loads(data)
            if name == "qualification":
                check_qualification(files, report)
            elif name == "propagation-paired":
                case = report["case"]
                require(len(report["samples"]) == 12, "paired trials")
                for s in report["samples"]:
                    log = files[f"{case}/{s['pair']}-{s['binary']}.log"].decode()
                    require(all(baseline[case][k] == v for k, v in run.metrics(log, "stream_stage").items()), case)
            else:
                expected = {"arbiter_128", "arbiter_256"} if name == "sweep-before" else baseline.keys()
                require(report["cases"].keys() == expected and report["flow"] == run.FLOW, name + " flow")
                for case, row in report["cases"].items():
                    require(row["mapped_sha256"] == baseline[case]["mapped_sha256"], case + " mapping")
                    check_case(files, case, row, report["repeats"])
            print(f"Verified {name}")


if __name__ == "__main__":
    main()
