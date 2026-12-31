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
GENERIC = "vendor/lowrisc_ip/ip/prim_generic/rtl/"
DV = "vendor/lowrisc_ip/dv/sv/dv_utils/"


def package(root):
    core = re.findall(r"^      - (rtl/\w+\.sv)$", (root / "ibex_core.core").read_text(), re.M)
    if len(core) != 21 or core[-1] != "rtl/ibex_core.sv":
        raise ValueError(core)
    files = [PRIM + f"prim_{p}_pkg.sv" for p in ("cipher", "util", "mubi", "secded")]
    files += ["rtl/ibex_pkg.sv", "rtl/ibex_cheriot_pkg.sv", *core, PRIM + "prim_lfsr.sv"]
    files += ["rtl/ibex_icache.sv", GENERIC + "prim_buf.sv"]
    files += [PRIM + f"prim_secded_inv_{width}_{op}.sv"
              for width in ("28_22", "39_32", "64_57") for op in ("enc", "dec")]
    extras = [PRIM + name for name in ("prim_assert.sv", "prim_assert_dummy_macros.svh",
              "prim_assert_sec_cm.svh", "prim_flop_macros.sv")]
    extras += [DV + "dv_fcov_macros.svh", "LICENSE", "NOTICE", "CREDITS.md", "ibex_core.core", "ibex_icache.core"]
    top = [GENERIC + f"prim_{name}.sv" for name in ("ram_1p_pkg", "ram_1p", "clock_gating")]
    top += ["rtl/ibex_register_file_ff.sv", "rtl/ibex_top.sv"]
    extras += [PRIM + "prim_util_memload.svh", "ibex_top.core"]
    hashes = {}
    with ZipFile(HERE / "sources.zip", "w") as archive:
        for path in files + top + extras:
            data = (root / path).read_bytes()
            hashes[path] = hashlib.sha256(data).hexdigest()
            archive.writestr(ZipInfo(path), data, compress_type=ZIP_DEFLATED)
    manifest = dict(repository="lowRISC/ibex", revision=REV, license="Apache-2.0",
                    sources=files, top_sources=top, sha256=hashes)
    (HERE / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    package(Path(sys.argv[1]))
