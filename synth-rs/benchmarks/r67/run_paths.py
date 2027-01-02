"""Collect paired R67 command timings in verified Ibex runs and fresh R65 checks."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from measure import prepare, launch, digest, environment, CLI, save
from spans import analyze, parse


def reference(timing, mapped):
    manifest = json.loads((timing / "summary.json").read_text())
    template = (HERE.parent / "r65/ibex.sdc").read_text()
    if (manifest["configuration"] != mapped.name or manifest["period_ns"] != 20.0 or
            (timing / "ibex.sdc").read_text() != template.replace("@PERIOD@", "20.0")):
        raise ValueError("expected the R65 20 ns scenario")
    flat = digest(timing / "flat.v")
    if flat != manifest["netlist_sha256"] or flat != digest(mapped / "flat.v"):
        raise ValueError("R64 and R65 assemblies differ")
    proc = subprocess.run(["sta", "-no_init", "-exit", HERE / "top.tcl"], text=True, cwd=timing,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=True)
    if "R67_DONE" not in proc.stdout or "Error:" in proc.stdout or "Warning:" in proc.stdout:
        raise RuntimeError(proc.stdout[-1500:])
    groups = {}
    for group in ("root", "gated"):
        for kind in ("max", "min"):
            key = group + "_" + kind
            raw = proc.stdout.split("BEGIN_" + key + "\n", 1)[1].split("END_" + key, 1)[0]
            checks = json.loads(raw)["checks"]
            groups[key] = [{k: c[k] for k in ("endpoint", "startpoint", "source_clock", "target_clock",
                                              "path_group", "path_type", "slack", "type")} for c in checks]
    return dict(groups=groups, flat=flat, period_ns=manifest["period_ns"],
                sdc=digest(timing / "ibex.sdc"), mapped=digest(mapped / "core_mapped.sv"),
                libraries={p.name:digest(p) for p in timing.glob("*.lib")})


def collect(dest, name, args):
    work = dest / name
    work.mkdir()
    scripts, outputs = prepare(work, name, None)
    ref = reference(args.timing / name, args.mapped / name)
    script = scripts["1"]
    samples = []
    reports = None
    for i in range(6):
        commands = ["report_paths all", "report_paths all -depth"]
        if i % 2 == 0:
            commands.reverse()
        # The report-free warm-up is the proof/export control.
        cmd = script if not i else script.replace("; stat;", "; " + "; ".join(commands) + "; stat;", 3)
        stem = work / str(i)
        sample = launch(work, cmd, True, stem, outputs)
        trace = parse(stem.with_suffix(".stderr").read_text())
        analyze(trace, sample["wall_ns"])
        lines = stem.with_suffix(".stdout").read_text().splitlines(keepends=True)
        plain = "".join(s for s in lines if not s.startswith("R67_"))
        hashes = sample["hashes"]
        hashes["stdout"] = hashlib.sha256(plain.encode()).hexdigest()
        if hashes["core_mapped.sv"] != ref["mapped"] or (i and hashes != samples[0]["hashes"]):
            raise ValueError("proof logs or netlists differ")
        spans = [s for s in trace if s.name == "report_paths"]
        if i:
            if len(spans) != 6:
                raise ValueError("expected two timings per stage")
            sample["elapsed_ns"] = {}
            for model in ("weighted", "depth"):
                offset = commands.index("report_paths all" + (" -depth" if model == "depth" else ""))
                sample["elapsed_ns"][model] = [s.duration for s in spans[offset::2]]
            sample["first_ns"] = spans[0].end - trace[0].start
            sample["first_model"] = "weighted" if i % 2 else "depth"
            rows = sorted(s for s in lines if s.startswith("R67_"))
            if reports is not None and rows != reports:
                raise ValueError("nondeterministic paths")
            reports = rows
        samples.append(sample)
        print(name, i, round(sample["wall_ns"]/1e9, 3), flush=True)
    data = dict(reference=ref, script=script, samples=samples, reports=reports)
    (dest / (name + ".json.gz")).write_bytes(gzip.compress(json.dumps(data).encode(), mtime=0))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", type=Path, default=Path("build/r67"))
    p.add_argument("--timing", type=Path, default=Path("build/r65"))
    p.add_argument("--mapped", type=Path, default=Path("build/r64"))
    args = p.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    save(args.out / "host.json",
         dict(binary=digest(CLI), environment=environment(),
              cpu=subprocess.check_output(["lscpu"], text=True)))
    for name in ("default", "icache"):
        collect(args.out.resolve(), name, args)


if __name__ == "__main__":
    main()
