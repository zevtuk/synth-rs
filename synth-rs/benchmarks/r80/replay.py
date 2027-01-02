"""Replay the release pairs in a clean build, retaining R72-compatible traces."""
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys


def replay(root, out, lib):
    sys.path.insert(0, str(root/"benchmarks/r66"))
    from measure import CLI, digest, environment, launch, prepare, save
    from spans import parse

    out.mkdir(parents=True)
    env = environment()
    env.update(cli=digest(CLI), cpus=sorted(os.sched_getaffinity(0)),
               cpu=next(line.split(":")[1].strip() for line in Path("/proc/cpuinfo")
                        .read_text().splitlines() if line.startswith("model name")),
               tree=subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"],
                                            cwd=root, text=True).strip())
    data = dict(environment=env, cases={})
    traces = dict(cli=env["cli"], cases={})
    for name in ("add-32", "alu-32", "add-128", "alu-128", "default", "icache"):
        folder = out/name
        folder.mkdir()
        scripts, outputs = prepare(folder, name, lib)
        with gzip.open(root/f"benchmarks/r69/{name}.json.gz") as stream:
            ref = json.load(stream)
        inputs = {p.name: digest(p) for p in folder.iterdir() if p.is_file()}
        serial = scripts["1"]
        if inputs != ref["inputs"] or serial != ref["command"]:
            raise ValueError(f"changed inputs or command for {name}: {inputs.keys() ^ ref['inputs'].keys()}")
        arithmetic = "-" in name
        parallel = serial.replace("-jobs 1", "-jobs 4 -memory-mib 512")
        flags = [] if arithmetic else ["--proof-jobs", "4", "--memory-mib", "64"]
        row = data["cases"][name] = dict(inputs=inputs, serial=serial,
                                          parallel=parallel, flags=flags, samples=[])
        for mode, command, args in (("serial", serial, []), ("parallel", parallel, flags)):
            sample = launch(folder, command, True, folder/mode, outputs, flags=args)
            if row["samples"] and sample["hashes"] != row["samples"][0]["hashes"]:
                raise ValueError(f"changed proof log or export for {name}/{mode}")
            row["samples"].append(sample)
            print(name, mode, sample["wall_ns"], flush=True)
            if not arithmetic and mode == "serial":
                cuts, = [s for s in parse((folder/"serial.stderr").read_text()) if s.name == "aig.cuts"]
                traces["cases"][name] = dict(sample, cut_ns=cuts.duration, nodes=cuts.size)
        save(out/"cpu.json", data)
    save(out/"trace.json", traces)


if __name__ == "__main__":
    replay(*(Path(p).resolve() for p in sys.argv[1:]))
