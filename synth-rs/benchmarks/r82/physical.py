"""Build fresh SG13G2 placement, CTS and nominal routed holdout checkpoints."""
import json
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
R79 = HERE.parent/"r79"
sys.path.insert(0, str(R79))
from measure import digest, r65


def build(root, source):
    work = root/"fifo"
    pdk = root/"pdk"
    pdk.mkdir()
    for name, expected in json.loads((R79/"pdk.json").read_text())["sha256"].items():
        path = source/Path(name).name
        if digest(path) != expected:
            raise ValueError(name)
        shutil.copyfile(path, pdk/path.name)
    lib, = pdk.glob("sg13*typ*.lib")
    (work/lib.name).write_text(r65.pin_load_only(lib.read_text()))
    shutil.copyfile(HERE/"fifo.sdc", work/"fifo.sdc")
    for tcl, threads in [(HERE/"place.tcl", 4), (HERE/"route.tcl", 5), (R79/"coverage.tcl", 1)]:
        path = work/(tcl.stem+".log")
        with path.open("w") as log:
            subprocess.run(["/usr/bin/time", "-f", "%e %M", "-o", tcl.stem+".time",
                            "openroad", "-threads", str(threads), "-no_init", "-exit", tcl],
                           cwd=work, stdout=log, stderr=subprocess.STDOUT, check=True)
        if "R79_DONE" not in path.read_text():
            raise ValueError(path)


if __name__ == "__main__":
    build(*map(Path, sys.argv[1:]))
