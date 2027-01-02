"""Prepare checked Ibex inputs, verify native cut counts and time the device."""
import argparse
import gzip
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys
from workload import workload, exhaustive

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from spans import parse

CLI = HERE.parents[1] / "target/release/synth-rs"


def native(folder, graph):
    with gzip.open(HERE.parent / f"r69/{folder.name}.json.gz") as f:
        script = json.load(f)["command"].split("write_verilog core_aig.sv;")[0]
    script = re.sub(r"write_verilog [^;]+;", "", script) + "; ".join(["cuts 2"] * 7)
    proc = subprocess.run([CLI, "--trace", "-p", script], cwd=folder, capture_output=True,
                          text=True, check=True, timeout=180)
    counts = re.findall(r"^cuts: k 2 AND roots (\d+) size1 (\d+) size2 (\d+)$", proc.stdout, re.M)
    a = str(graph["ands"])
    times = [s.duration for s in parse(proc.stderr) if s.name == "aig.cuts"]
    if counts != [(a, a, str(graph["merges"]))] * 7 or len(times) != 7:
        raise ValueError((counts, graph))
    graph["native_cut_ns"] = times


def run(out, driver):
    data = json.loads((out/"trace.json").read_text())
    if sha256(CLI.read_bytes()).hexdigest() != data["cli"]:
        raise ValueError("synthesis executable changed after trace")
    for name, sample in data["cases"].items():
        jobs, graph = workload((out/name/"core_aig.sv").read_bytes(), sample)
        native(out/name, graph)
        sample.update(graph)
        (out/f"{name}.bin").write_bytes(jobs)
    (out/"exhaustive.bin").write_bytes(exhaustive())
    data["gpu"] = subprocess.check_output(["nvidia-smi", "--query-gpu=name,driver_version,memory.total",
                                           "--format=csv,noheader"], text=True).strip()
    data["compiler"] = subprocess.check_output(["g++", "--version"], text=True).splitlines()[0]
    probe = out/"probe"
    subprocess.run(["g++", "-std=c++17", "-O3", "-march=native", "-Wall", "-Wextra", "-Werror",
                    HERE/"probe.cpp", "-o", probe, "-L"+driver, "-lcuda"], check=True)
    for name in ("exhaustive", *data["cases"]):
        log = subprocess.check_output([probe, HERE/"merge.ptx", out/f"{name}.bin"], text=True)
        lines = log.splitlines()
        if not lines[-1].startswith("device "):
            raise ValueError("incomplete device run")
        data[name] = lines
        print(name, lines[-1], flush=True)
    (out/"samples.json.gz").write_bytes(gzip.compress(json.dumps(data).encode(), mtime=0))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--driver", default="/usr/lib/wsl/lib")
    args = parser.parse_args()
    run(args.out.resolve(), args.driver)
