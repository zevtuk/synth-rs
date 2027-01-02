"""Time a fixed physical implementation under each R79 analysis view."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
from hashlib import sha256
from itertools import product
from connectivity import normalize
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/"r65"))
import run as r65

TOPS = ("default", "icache")
STAGES = ("flat", "placed", "cts", "global", "routed")
CORNERS = ("typ", "slow")
MODES = ("open", "functional")


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def baseline(top):
    with gzip.open(HERE.parent/"r67"/(top+".json.gz")) as f:
        return json.load(f)


def validate(folder):
    ref = baseline(folder.name)["reference"]
    for name, expected in {"flat.v": ref["flat"], "ibex.sdc": ref["sdc"], **ref["libraries"]}.items():
        if digest(folder/name) != expected:
            raise ValueError(f"R67 input changed: {folder/name}")


def measure(root, top, stage, corner, mode):
    src = root/top
    dest = src/f"{stage}-{corner}-{mode}"
    dest.mkdir()
    for name in ["ibex.sdc", "design.v"] + (["design.spef"] if stage != "flat" else []):
        path = src/name.replace("design.", stage+".")
        if stage != "flat" and name == "design.v":
            normalize(path, dest/name)
        else:
            (dest/name).symlink_to(path)
    libs = list((root/"pdk").glob(f"*_{corner}_*.lib"))
    if len(libs) != 3:
        raise ValueError(libs)
    for lib in libs:
        if lib.name.startswith("sg13"):
            (dest/lib.name).write_text(r65.pin_load_only(lib.read_text()))
        elif top == "icache":
            (dest/lib.name).symlink_to(lib)
    with (dest/"sta.log").open("w") as log:
        subprocess.run(["sta", "-no_init", "-exit", HERE/"views.tcl"], cwd=dest,
                       env=dict(os.environ, MODE=mode), stdout=log, stderr=subprocess.STDOUT,
                       check=True, timeout=300)
    if "R79_DONE" not in (dest/"sta.log").read_text():
        raise ValueError(str(dest))
    print(top, stage, corner, mode, flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--jobs", type=int, default=2)
    p.add_argument("--stages", nargs="+", choices=STAGES, default=STAGES)
    args = p.parse_args()
    root = args.root.resolve()
    for top in TOPS:
        validate(root/top)
    with ThreadPoolExecutor(args.jobs) as pool:
        list(pool.map(lambda row: measure(root, *row), product(TOPS, args.stages, CORNERS, MODES)))
