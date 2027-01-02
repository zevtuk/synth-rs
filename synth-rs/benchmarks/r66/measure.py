"""Linux serial driver for paired plain and traced fresh CLI processes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
from time import perf_counter_ns

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(HERE.parent / p) for p in ("r31", "r64")]
import run as ibex
import sg13g2

CLI = ROOT / "target/release/synth-rs"
CASES = ("add-32", "alu-32", "add-128", "alu-128", "default", "icache", "core")


def digest(path):
    # Keep the driver's resident footprint small across fork/exec. Reading
    # whole Ibex exports here can inflate wait4 peaks on later small cases.
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        while block := stream.read(65536):
            sha.update(block)
    return sha.hexdigest()


def save(path, obj):
    path.write_text(json.dumps(obj, indent=2, sort_keys=True) + "\n")


def environment():
    def capture(*cmd):
        return subprocess.check_output(cmd, cwd=ROOT, text=True, stderr=subprocess.DEVNULL).strip()

    # git HEAD alone omits uncommitted instrumentation.
    files = capture("git", "ls-files", "-co", "--exclude-standard", "--",
                    "crates", "Cargo.lock", "Cargo.toml").splitlines()
    inputs = {path: digest(ROOT / path) for path in sorted(files)}
    cgroups = {}
    for line in Path("/proc/self/cgroup").read_text().splitlines():
        if line.startswith("0::/"):
            group = Path("/sys/fs/cgroup") / line[4:]
            for key in ("memory.max", "cpu.max"):
                if (group / key).is_file():
                    cgroups[key] = (group / key).read_text().strip()
    return dict(build="cargo build --locked --release -p synth-rs-cli --features slang",
                rustflags=os.getenv("RUSTFLAGS", ""), python=platform.python_version(),
                source_sha256=hashlib.sha256(json.dumps(inputs, sort_keys=True).encode()).hexdigest(),
                cgroup=cgroups, os=platform.freedesktop_os_release()["PRETTY_NAME"],
                slang=capture("git", "-C", "build/slang", "rev-parse", "HEAD"),
                cargo=capture("cargo", "-V"), sta=capture("sta", "-version"),
                yosys=capture("yosys", "-V"), verilator=capture("verilator", "--version"),
                iverilog=capture("iverilog", "-V").splitlines()[0])


def prepare(folder, case, lib):
    if "-" in case:
        if not lib or digest(lib) != json.loads((HERE.parent / "adaptive-reference.json").read_text())["liberty"]:
            raise ValueError("provide the P5 Nangate library with --lib")
        if not (folder.parent / "cells.lib").exists():
            shutil.copyfile(lib, folder.parent / "cells.lib")
        if digest(folder.parent / "cells.lib") != digest(lib):
            raise ValueError("P5 library changed")
        family, width = case.split("-")
        # P5 and R31 each have their own module named run.
        cmd = subprocess.check_output([sys.executable, "-B", "-c",
            "import qor,sys;from pathlib import Path;"
            "qor.prepare(Path(sys.argv[1]), sys.argv[2], int(sys.argv[3]));"
            "print(qor.carry_flows()['auto'][-1])", folder, family, width],
            text=True, cwd=HERE.parent).strip()
        return {str(n): cmd.replace("synth_auto", f"synth_auto -jobs {n}") for n in (1, 3)}, ["mapped.v"]
    top = case != "core"
    sources = ibex.unpack(folder, top=top)
    if top:
        sg13g2.build(folder)
        config = ibex.top_sim.CONFIGS[case]
    else:
        ibex.build(folder)
        config = ibex.DEFAULT
    cmd = ibex.logic_command(sources, config, "ibex_top" if top else "ibex_core",
                             "sg13g2" if top else "extended")
    return {"1": cmd}, ["core.sv", "core_bits.sv", "core_aig.sv", "core_mapped.sv"]


def launch(folder, command, traced, stem, outputs, *, binary=CLI, flags=()):
    for output in outputs:
        (folder / output).unlink(missing_ok=True)
    args = [binary, *flags, *(["--trace"] if traced else []), "-p", command]
    with stem.with_suffix(".stdout").open("wb") as out, stem.with_suffix(".stderr").open("wb") as err:
        start = perf_counter_ns()
        with subprocess.Popen(args, cwd=folder, stdout=out, stderr=err) as child:
            _, status, usage = os.wait4(child.pid, 0)
            elapsed = perf_counter_ns() - start
            child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise RuntimeError(f"failed {stem}, see {err.name}")
    stdout = Path(out.name).read_text()
    lines = Path(err.name).read_text().splitlines()
    if traced != any(line.startswith("R66_V1 ") for line in lines):
        raise ValueError(f"unexpected trace mode for {stem}")
    if "active mapped proof Equivalent (UNSAT)" not in stdout:
        raise ValueError(f"missing mapped proof for {stem}")
    hashes = {output: digest(folder / output) for output in outputs}
    hashes["stdout"] = digest(Path(out.name))
    diagnostics = [line for line in lines if not line.startswith("R66_V1 ")]
    if diagnostics:
        raise ValueError((stem, diagnostics[:4]))
    return dict(wall_ns=elapsed, user_s=usage.ru_utime, system_s=usage.ru_stime,
                rss_kib=usage.ru_maxrss, minor_faults=usage.ru_minflt,
                voluntary_switches=usage.ru_nvcsw, involuntary_switches=usage.ru_nivcsw,
                hashes=hashes)


def measure(dest, case, lib, repeats):
    folder = dest / case
    folder.mkdir()
    start = perf_counter_ns()
    scripts, outputs = prepare(folder, case, lib)
    preparation = perf_counter_ns() - start
    inputs = {p.name: digest(p) for p in folder.iterdir() if p.is_file()}
    if "-" in case:
        inputs["../cells.lib"] = digest(folder.parent / "cells.lib")
    save(folder / "inputs.json", dict(files=inputs, scripts=scripts, prepare_ns=preparation))
    logs = folder / "logs"
    logs.mkdir()
    reference = None
    for i in range(repeats + 1):
        modes = [(n, flag) for flag in (False, True) for n in scripts]
        if not i:
            modes = [(n, False) for n in scripts]
        elif i % 2 == 0:
            modes.reverse()
        for jobs, traced in modes:
            stem = logs / f"{i}-{jobs}-{'trace' if traced else 'plain'}"
            sample = launch(folder, scripts[jobs], traced, stem, outputs)
            if reference is None:
                reference = sample["hashes"]
            if reference != sample["hashes"]:
                raise ValueError(f"output or proof log changed at {stem}")
            save(stem.with_suffix(".json"), sample)
            print(case, stem.name, round(sample["wall_ns"]/1e9, 3), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--lib", type=Path)
    parser.add_argument("--case", choices=CASES, action="append")
    parser.add_argument("--repeats", type=int, default=5)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    dest = args.output.resolve()
    dest.mkdir(parents=True)
    save(dest / "host.json", dict(binary=digest(CLI), kernel=platform.release(),
        cpu=subprocess.check_output(["lscpu"], text=True), affinity=sorted(os.sched_getaffinity(0)),
        git=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        memory=Path("/proc/meminfo").read_text().splitlines()[0],
        rust=subprocess.check_output(["rustc","-Vv"], text=True), repeats=args.repeats))
    save(dest / "environment.json", environment())
    for case in args.case or CASES:
        measure(dest, case, args.lib, args.repeats)


if __name__ == "__main__":
    main()
