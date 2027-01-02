"""Quick CLI checks for parallel timing search, full audit and memory fallback."""
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

from measure import CLI, HERE, registers

sys.path.insert(0, str(HERE.parent / "r66"))
from spans import parse, analyze


def check(work, falling):
    template = registers(work, 16, falling).replace("report_timing 1", "report_timing 100")
    mapped = work / "mapped.v"

    def run(flags, audit=False):
        mapped.unlink(missing_ok=True)
        script = template.replace("-recover-area", "-recover-area " + flags)
        env = os.environ.copy()
        env.pop("SYNTH_RS_CHECK_INCREMENTAL", None)
        if audit:
            env["SYNTH_RS_CHECK_INCREMENTAL"] = "1"
        return subprocess.run([CLI, "--trace", "-p", script], cwd=work, env=env,
                              text=True, capture_output=True, timeout=30)

    reference = None
    for flags, lanes, audit in [("", 1, False), ("-jobs 4 -memory-mib 1", 1, False),
                                ("-jobs 4 -memory-mib 20", 2, False),
                                ("-jobs 4 -memory-mib 256", 4, False),
                                ("-jobs 4 -memory-mib 256", 4, True)]:
        proc = run(flags, audit)
        if proc.returncode or "active mapped proof Equivalent (UNSAT)" not in proc.stdout:
            raise ValueError(proc.stderr[-1000:])
        spans = parse(proc.stderr)
        analyze(spans, spans[0].end)
        if max(s.size for s in spans if s.name == "batch") != lanes:
            raise ValueError((flags, [(s.name, s.size) for s in spans if s.name.startswith("budget")]))
        counters = re.search(r"incremental timing: screened (\d+) avoided (\d+)", proc.stdout)
        screened, avoided = map(int, counters.groups())
        if (bool(screened) == falling or bool(avoided) != (not falling and not audit)
                or "changes 1 truncated false" not in proc.stdout):
            raise ValueError(counters[0])
        result = proc.stdout.replace(counters[0], ""), mapped.read_bytes()
        if reference is None:
            reference = result
        if result != reference:
            raise ValueError("search, timing, proof or netlist changed")
    for invalid in ("-jobs 0", "-jobs 2 -jobs 2", "-memory-mib -1",
                    "-memory-mib 0", "-memory-mib 8 -memory-mib 8", "-jobs 4 -max-area 0"):
        proc = run(invalid)
        if proc.returncode != 1 or mapped.exists():
            raise ValueError(f"failed to reject {invalid}")


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        for falling in (False, True):
            check(Path(tmp), falling)
    print("PASS parallel timing trials, full audit, bounded workers and fail-closed export")
