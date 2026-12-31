"""Recreate the exact offline archive from the recorded IHP checkout."""
import argparse
import hashlib
from io import BytesIO
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from sg13g2 import BANKS, CORNER, HERE, SHA256


def files():
    yield "LICENSE"
    root = "ihp-sg13g2/libs.ref/sg13g2_"
    macros = [f"RM_IHPSG13_1P_{d}x{w}_c2_bm_bist" for d, _, w in BANKS]
    for macro in macros:
        yield root + "sram/lib/" + macro + CORNER
    for macro in macros:
        yield root + "sram/verilog/" + macro + ".v"
    yield root + "sram/verilog/RM_IHPSG13_1P_core_behavioral_bm_bist.v"
    yield root + "stdcell/lib/sg13g2_stdcell" + CORNER
    yield root + "stdcell/verilog/sg13g2_stdcell.v"
    yield root + "stdcell/verilog/sg13g2_udp.v"


def pin(root):
    buf = BytesIO()
    with ZipFile(buf, "w") as z:
        for path in files():
            z.writestr(ZipInfo(path), (root / path).read_bytes(), ZIP_DEFLATED)
    digest = hashlib.sha256(buf.getvalue()).hexdigest()
    if digest != SHA256:
        raise ValueError(f"unexpected archive SHA256 {digest}")
    (HERE / "sg13g2.zip").write_bytes(buf.getvalue())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    pin(parser.parse_args().checkout)
