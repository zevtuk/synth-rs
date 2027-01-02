"""Independently audit, simulate and time the actual R80 Ibex exports."""
from decimal import Decimal
from hashlib import sha256
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys


def verify(root, out, name):
    sys.path.insert(0, str(root/"benchmarks/r64"))
    from qualify import audit, simulate, ibex, sg13g2

    src = out/name
    work = out/"verification"/name
    work.mkdir(parents=True)
    sources = ibex.unpack(work, top=True)
    sg13g2.build(work)
    for file in ("core.sv", "core_mapped.sv"):
        shutil.copyfile(src/file, work/file)
    total = re.search(r"storage map: .* total area ([\d.]+)", (src/"serial.stdout").read_text())[1]
    audit(work, name, Decimal(total))
    subprocess.run([sys.executable, "-B", root/"benchmarks/r65/run.py", "--input", work.parent,
                    "--out", out/"timing", "--top-config", name], check=True)
    simulate(work, name, sources)
    hashes = {file: sha256((work/file).read_bytes()).hexdigest()
              for file in ("core.sv", "core_mapped.sv", "flat.v")}
    (work/"verified.json").write_text(json.dumps(hashes))


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
