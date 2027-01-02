"""Build the placement, CTS, routing and nominal extraction checkpoints."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
from urllib.request import urlopen

from measure import HERE, TOPS, digest, validate


def prepare(folder, checkout):
    pins = json.loads((HERE/"pdk.json").read_text())
    folder.mkdir()
    for path, expected in pins["sha256"].items():
        output = folder/Path(path).name
        if checkout:
            shutil.copyfile(checkout/path, output)
        else:
            url = "https://raw.githubusercontent.com/IHP-GmbH/IHP-Open-PDK/"
            with urlopen(url+pins["revision"]+"/"+path, timeout=90) as r:
                output.write_bytes(r.read())
        if digest(output) != expected:
            raise ValueError(f"wrong SG13G2 file: {path}")


def build(src, root, top):
    folder = root/top
    validate(src/top)
    folder.mkdir()
    for pattern in ("flat.v", "ibex.sdc", "*typ*.lib", "LICENSE", "NOTICE", "IHP-LICENSE", "CREDITS.md"):
        for path in (src/top).glob(pattern):
            shutil.copyfile(path, folder/path.name)
    for script, log, threads in [("physical", "place", 4), ("route", "route", 5), ("coverage", "routed", 1)]:
        path = folder/(log+".log")
        with path.open("w") as f:
            subprocess.run(["openroad", "-threads", str(threads), "-no_init", "-exit",
                            HERE/(script+".tcl")], cwd=folder, env=dict(os.environ, TOP=top),
                           stdout=f, stderr=subprocess.STDOUT, check=True)
        if "R79_DONE" not in path.read_text():
            raise ValueError(f"incomplete OpenROAD run in {path}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("r65", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("--pdk", type=Path, help="use local IHP-Open-PDK checkout instead of download")
    args = parser.parse_args()
    args.root.mkdir(parents=True)
    prepare(args.root/"pdk", args.pdk)
    for name in TOPS:
        build(args.r65, args.root, name)
