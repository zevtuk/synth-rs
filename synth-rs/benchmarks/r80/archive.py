"""Collect the clean checkout's transcripts and freeze the evidence dependencies."""
import gzip
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
PINS = ("r31/manifest.json", "r12/matrix.json", "r25/manifest.json", "r66/samples.json.gz",
        "adaptive-reference.json", "r75/manifest.json", "r75/sources.zip",
        "r79/observations.json.gz", "r79/pdk.json", "r65/ibex.sdc")


def pins(folder):
    return {path: sha256((folder/path).read_bytes()).hexdigest() for path in PINS}


def collect(root, out):
    release = root/"build/release-slang"
    if subprocess.check_output(["git", "status", "--porcelain"], cwd=root):
        raise ValueError("dirty checkout")
    cpu = json.loads((out/"cpu.json").read_text())
    if sha256((root/"target/release/synth-rs").read_bytes()).hexdigest() != cpu["environment"]["cli"]:
        raise ValueError("binary changed")
    tree = subprocess.check_output(["git", "rev-parse", "HEAD^{tree}"], cwd=root, text=True).strip()
    if tree != cpu["environment"]["tree"]:
        raise ValueError("source tree changed")
    files = ("cases.txt", "tests.txt", "parity.txt", "results.json")
    for name, row in cpu["cases"].items():
        for mode, sample in zip(("serial", "parallel"), row["samples"], strict=True):
            for key, digest in sample["hashes"].items():
                path = out/name/(mode+".stdout" if key == "stdout" else key)
                if sha256(path.read_bytes()).hexdigest() != digest:
                    raise ValueError(f"changed output {path}")
        row["stdout"] = (out/name/"serial.stdout").read_text()
        if "-" not in name:
            work = out/"verification"/name
            row.update(verified=json.loads((work/"verified.json").read_text()),
                       area=json.loads((work/"area.json").read_text()),
                       simulation=(out/f"{name}.log").read_text().splitlines(),
                       timing=json.loads((out/"timing"/name/"summary.json").read_text()))
    return dict(cpu=cpu, pins=pins(root/"benchmarks"),
                release={n: (release/n).read_text() for n in files},
                external=json.loads((root/"build/external/results.json").read_text()))


if __name__ == "__main__":
    root, out = map(Path, sys.argv[1:])
    payload = collect(root, out)
    (out/"evidence.json.gz").write_bytes(gzip.compress(json.dumps(payload).encode(), mtime=0))
