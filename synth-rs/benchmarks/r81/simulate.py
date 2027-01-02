"""Replay R64 upstream traces on the new flat assemblies, including buffered reset."""
from contextlib import redirect_stdout
import gzip
from hashlib import sha256
import json
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/"r64"))
from qualify import ibex, sg13g2, simulate


def run(src, trial, name):
    folder = trial/name
    with gzip.open(HERE.parent/"r80/evidence.json.gz") as f:
        ref = json.load(f)["cpu"]["cases"][name]["verified"]
    with TemporaryDirectory(dir=trial) as tmp:
        work = Path(tmp)
        sources = ibex.unpack(work, top=True)
        sg13g2.build(work)
        mapped = src/name/"core_mapped.sv"
        flat = folder/"flat.v"
        plan = json.loads((folder/"repair.json").read_text())
        if (sha256(mapped.read_bytes()).hexdigest() != ref[mapped.name]
                or sha256(flat.read_bytes()).hexdigest() != plan["candidate"]
                or plan["original"] != ref["flat.v"]):
            raise ValueError("changed simulation inputs")
        for path in (mapped, flat):
            shutil.copyfile(path, work/path.name)
        (work/"flat.f").write_text("models.v\nflat.v\n")
        with (folder/"simulation.log").open("w") as output, redirect_stdout(output):
            simulate(work, name, sources)
            print("Verified", plan["candidate"])


if __name__ == "__main__":
    for top in ("default", "icache"):
        run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), top)
