"""Build two reproducible synthetic libraries from the shared teaching cells."""
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BASE = ROOT / "examples/techlib"
SOURCES = [BASE / "educational", HERE.parent / "r25/extra", HERE / "cells"]
TARGETS = ("extended", "compact")


def build(folder):
    folder.mkdir(exist_ok=True, parents=True)
    base, *extras = [p.with_suffix(".lib").read_text() for p in SOURCES]
    lib = base.rstrip()[:-1] + "".join(extras) + "}\n"
    models = "\n".join(p.with_suffix(".v").read_text() for p in SOURCES)
    for target in TARGETS:
        text = lib.replace("library (educational)", f"library ({target})")
        verilog = models
        if target == "compact":
            for name in ("AND3", "AOI21", "OAI21", "HA", "XNOR2", "NOR2", "OR2"):
                text, count = re.subn(rf"  cell \({name}\) .*?\n  \}}\n", "", text, flags=re.S)
                verilog, models_removed = re.subn(rf"module {name}\(.*?endmodule\n", "", verilog, flags=re.S)
                if count != 1 or models_removed != 1:
                    raise ValueError(name)
        (folder / f"{target}.lib").write_text(text)
        (folder / f"{target}.v").write_text(verilog)


if __name__ == "__main__":
    build(Path(sys.argv[1]))
