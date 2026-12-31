"""Fast offline SG13G2 contract checks for both CI builds."""
import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import sg13g2

ROOT = sg13g2.HERE.parents[1]
FIXTURES = ROOT / "crates/cli/tests/fixtures"


def check(work, frontend):
    def run(*args):
        return subprocess.run(args, cwd=work, text=True, check=True, stdout=subprocess.PIPE).stdout

    def simulate(*args):
        run("iverilog", "-g2012", "-s", "tb", "-o", "sim", "models.v", "bindings.v", *args)
        return run("vvp", "-N", "sim")

    sg13g2.build(work)
    if "PASS storage and register models" not in simulate(sg13g2.HERE / "cells_tb.sv"):
        raise ValueError("incomplete storage simulation")
    (work / "sram.sv").write_bytes((FIXTURES / "sram.sv").read_bytes())
    script = (f"read_liberty sg13g2.lib; read_verilog sram.sv; synth -frontend {frontend}; "
              "bitblast; aig; techmap 2 -storage storage.cells; equiv; stat; write_verilog bank.v")
    log = run(ROOT / "target/release/synth-rs", "-p", script)
    for expected in ("Step proof Equivalent (UNSAT)", "storage cell: IHP_RAM512X16 count 1",
                     "equiv: bitblast -> active mapped proof Equivalent (UNSAT)"):
        if expected not in log:
            raise ValueError((expected, log[-1800:]))
    simulate("-DMASKED", "bank.v", FIXTURES / "sram_tb.sv")
    print("PASS SG13G2", frontend, "registers, latches, gate, tag, line and 512x16 masked bank")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--frontend", choices=("native", "slang"), default="native")
    with TemporaryDirectory() as folder:
        check(Path(folder), parser.parse_args().frontend)
