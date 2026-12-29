"""Rebuild the offline subset from an unpacked upstream archive."""
import hashlib
import json
from pathlib import Path
import re
import sys
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

HERE = Path(__file__).resolve().parent
REV = "35c95d7a1324bcb6cd0a89c4276949301e8b4823"
PRIM = "vendor/lowrisc_ip/ip/prim/rtl/"
DV = "vendor/lowrisc_ip/dv/sv/dv_utils/"


def package(root):
    core = re.findall(r"^      - (rtl/\w+\.sv)$", (root / "ibex_core.core").read_text(), re.M)
    if len(core) != 21 or core[-1] != "rtl/ibex_core.sv":
        raise ValueError(core)
    files = [PRIM + f"prim_{p}_pkg.sv" for p in ("cipher", "util", "mubi", "secded")]
    files += ["rtl/ibex_pkg.sv", "rtl/ibex_cheriot_pkg.sv", *core, PRIM + "prim_lfsr.sv"]
    extras = [PRIM + name for name in ("prim_assert.sv", "prim_assert_dummy_macros.svh",
              "prim_assert_sec_cm.svh", "prim_flop_macros.sv")]
    extras += [DV + "dv_fcov_macros.svh", "LICENSE", "NOTICE", "CREDITS.md", "ibex_core.core"]
    hashes = {}
    with ZipFile(HERE / "sources.zip", "w") as archive:
        for path in files + extras:
            data = (root / path).read_bytes()
            hashes[path] = hashlib.sha256(data).hexdigest()
            archive.writestr(ZipInfo(path), data, compress_type=ZIP_DEFLATED)
    manifest = dict(repository="lowRISC/ibex", revision=REV, license="Apache-2.0",
                    sources=files, sha256=hashes)
    (HERE / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    package(Path(sys.argv[1]))
