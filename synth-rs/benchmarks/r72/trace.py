"""Measure the whole cut stage in verified R71 Ibex commands."""
import gzip
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "r66"))
from measure import CLI, digest, launch, prepare, save
from spans import parse


def collect(out):
    out.mkdir(parents=True)
    data = {"cli": digest(CLI), "cases": {}}
    for name in ("default", "icache"):
        folder = out / name
        folder.mkdir()
        scripts, outputs = prepare(folder, name, None)
        with gzip.open(HERE.parent / f"r69/{name}.json.gz") as stream:
            reference = json.load(stream)
        if scripts["1"] != reference["command"]:
            raise ValueError("changed qualification command")
        sample = launch(folder, scripts["1"], True, folder/"trace", outputs)
        if sample["hashes"] != reference["samples"][0]["hashes"]:
            raise ValueError("proof or export changed")
        spans = parse((folder/"trace.stderr").read_text())
        cuts, = [s for s in spans if s.name == "aig.cuts"]
        sample.update(cut_ns=cuts.duration, nodes=cuts.size)
        data["cases"][name] = sample
        print(name, sample, flush=True)
        save(out/"trace.json", data)


if __name__ == "__main__":
    collect(Path(sys.argv[1]).resolve())
