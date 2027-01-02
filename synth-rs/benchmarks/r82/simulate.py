"""Check FIFO behavior against a queue at RTL and after physical implementation."""
from pathlib import Path
import subprocess
import sys

TB = Path(__file__).resolve().with_name("tb.sv")


def simulate(work, stages):
    def run(*cmd):
        result = subprocess.run(cmd, cwd=work, capture_output=True, text=True, timeout=180)
        if result.returncode:
            raise ValueError((cmd, result.stdout[-500:], result.stderr[-500:]))
        return result.stdout

    run("verilator", "--binary", "-j", "4", "--timing", "-Wno-fatal", "--top-module", "tb",
        "-DCOMMON_CELLS_ASSERTS_OFF", "-DNO_SYNOPSYS_FF", "-I.", "cc_pkg.sv", "cc_fifo.sv", TB)
    reports = {"source": run("./obj_dir/Vtb")}
    for stage in stages:
        run("iverilog", "-g2012", "-DSYNTHESIS", "-s", "tb", "-o", "sim",
            "models.v", stage+".v", TB)
        reports[stage] = run("vvp", "sim")
    for stage, log in reports.items():
        if "PASS 1024 cycles" not in log.splitlines():
            raise ValueError(stage)
    return {k: "PASS 1024 cycles" for k in reports}


if __name__ == "__main__":
    print(simulate(Path(sys.argv[1]), sys.argv[2:]))
