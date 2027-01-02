"""Run R79 physical checkpoints on the verified R80 inputs and bounded candidates."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
R79 = HERE.parent/"r79"
sys.path.insert(0, str(R79))
from measure import TOPS, baseline, digest


def reference(top):
    with gzip.open(HERE.parent/"r80/evidence.json.gz") as f:
        return json.load(f)["cpu"]["cases"][top]


def validate(folder):
    ref = baseline(folder.name)["reference"]
    expected = {"flat.v": reference(folder.name)["verified"]["flat.v"],
                "ibex.sdc": ref["sdc"], **ref["libraries"]}
    for name, sha in expected.items():
        if digest(folder/name) != sha:
            raise ValueError(f"changed R80 input {folder/name}")


def build(args, top):
    folder = args.root/top
    src = args.src/top
    validate(src)
    folder.mkdir()
    for pattern in ("flat.v", "ibex.sdc", "*typ*.lib", "LICENSE", "NOTICE", "IHP-LICENSE", "CREDITS.md"):
        for path in src.glob(pattern):
            shutil.copyfile(path, folder/path.name)
    if args.repair:
        from distribute import candidate
        candidate(src.resolve(), folder)
    for script, log, threads in [("physical", "place", 4), ("route", "route", 5), ("coverage", "routed", 1)]:
        path = folder/(log+".log")
        with path.open("w") as f:
            subprocess.run(["/usr/bin/time", "-f", "%e %M", "-o", log+".time",
                            "openroad", "-threads", str(threads), "-no_init", "-exit",
                            R79/(script+".tcl")], cwd=folder, env=dict(os.environ, TOP=top),
                           stdout=f, stderr=subprocess.STDOUT, check=True)
        if "R79_DONE" not in path.read_text():
            raise ValueError(f"incomplete OpenROAD run in {path}")
        print(top, log, flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("src", type=Path)
    p.add_argument("root", type=Path)
    p.add_argument("pdk", type=Path)
    p.add_argument("--repair", action="store_true", help="use completed baseline global views")
    args = p.parse_args()
    args.root.mkdir(parents=True)
    (args.root/"pdk").mkdir()
    for path, sha in json.loads((R79/"pdk.json").read_text())["sha256"].items():
        lib = args.pdk/Path(path).name
        if digest(lib) != sha:
            raise ValueError(path)
        shutil.copyfile(lib, args.root/"pdk"/lib.name)
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(lambda top: build(args, top), TOPS))
