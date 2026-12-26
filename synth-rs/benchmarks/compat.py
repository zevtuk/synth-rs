#!/usr/bin/env python3
"""M12 native compatibility study. Preserve every failed command and diagnostic."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

import corpus
from corpus import require
import formal_m12
import profiling
import run

EVIDENCE = run.ROOT.parent / "docs/synth-rs/m12"
CONTROLS = {"cc_binary_to_gray": ("tb_gray.sv", 2), "cc_gray_to_binary": ("tb_gray.sv", 2),
            "cc_stream_filter": ("tb_filter.sv", 8)}


BENCHES = {
    **CONTROLS,
    "cc_edge_propagator_tx": ("tb_edge.sv", 28672),
    "lfsr": ("tb_lfsr.sv", 1024),
    "sqrt_int": ("tb_sqrt.sv", 2048),
    "bitmap_addr": ("tb_bitmap.sv", 2048),
    "uart_baud": ("tb_baud.sv", 65536),
    "display_480p": ("tb_display.sv", 420116),
}
MAPPINGS = set(BENCHES)


def flow(case):
    reads = "".join(f"read_verilog {path}; " for path in case["sources"])
    return run.FLOW.replace("read_verilog input.sv; synth;", reads + "synth -top " + case["top"] + ";")


def invoke(directory, command):
    try:
        result = subprocess.run(command, cwd=directory, capture_output=True, timeout=corpus.TIMEOUT)
        code = result.returncode
    except subprocess.TimeoutExpired as exc:
        result, code = exc, None
    except OSError as exc:
        return dict(command=command, exit_code=None, stdout="", stderr=str(exc), launch_error=True)
    return dict(command=command, exit_code=code, stdout=(result.stdout or b"").decode(),
                stderr=(result.stderr or b"").decode())


def diagnostic(stderr):
    match = re.search(r'^error: (?:(.+?):(\d+):(\d+): )?(E_[A-Z_]+): (.*)$', stderr, re.M)
    if not match:
        return None
    path, line, column, code, message = match.groups()
    location = dict(path=path, line=int(line), column=int(column)) if path else None
    return dict(code=code, location=location, message=message)


def classify(case, result, emitted):
    script = flow(case)
    require(result["command"][1:] == ["--profile", "-p", script], "wrong native command")
    stdout, stderr = result["stdout"], result["stderr"]
    commands = script.split("; ")
    completed = []
    failed = None
    for index, verb, status in re.findall(r"^M10_PASS (\d+) (\w+) \d+ (ok|error)$", stderr, re.M):
        i = len(completed)
        require(failed is None and int(index) == i + 1 and i < len(commands)
                and commands[i].split()[0] == verb, "invalid stage sequence")
        if status == "ok":
            completed.append(commands[i])
        else:
            failed = commands[i]
    reported_failure = failed is not None
    code = result["exit_code"]
    error = diagnostic(stderr)
    if code != 0 and failed is None and len(completed) < len(commands):
        failed = commands[len(completed)]
    record = dict(last_completed=completed[-1] if completed else None,
                  first_failure=failed, diagnostic=error)
    if code != 0:
        require(not emitted, "failed run published a mapping")
        status = "timeout" if code is None and not result.get("launch_error") else "tool_error"
        if code == 1 and reported_failure and error:
            kinds = {"E_UNSUPPORTED": "unsupported", "E_SYNTAX": "syntax",
                     "E_LIMIT": "limit", "E_EQUIV": "verification_error"}
            status = kinds.get(error["code"], "rejected")
            if failed.startswith("read_verilog ") and error["code"] == "E_CLI" and (
                    error["message"] == "only one read_verilog is allowed per session"):
                status = "multiple_sources"
        return dict(record, status=status)
    require(emitted and completed == commands and not error, "incomplete successful run")
    trace = profiling.parse(stderr, script)
    profiling.validate(stdout, trace, run.STAGES)
    return dict(record, status="mapped", metrics=run.metrics(stdout, case["top"]))


def simulate(folder, case):
    top = case["top"]
    bench, count = BENCHES[top]
    text = (corpus.DIRECTORY / bench).read_text()
    (folder / bench).write_text(text.replace("DUT_MODULE", top))
    calls = []
    for name, sources in (("rtl", case["sources"]), ("mapped", ["mapped.v", "../educational.v"])):
        cmd = ["iverilog", "-g2012", "-gstrict-expr-width", "-s", "tb",
               "-o", name + ".sim", *sources, bench]
        calls.append(invoke(folder, cmd))
        if calls[-1]["exit_code"] != 0:
            break
        calls.append(invoke(folder, ["vvp", "-N", name + ".sim"]))
        if calls[-1]["exit_code"] != 0:
            break
    passed = (len(calls) == 4 and all(c["exit_code"] == 0 for c in calls)
              and calls[1]["stdout"] == calls[3]["stdout"] == f"PASS {count}\n")
    return dict(bench=bench, sha256=run.digest(folder / bench), calls=calls, passed=passed)


def build():
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "synth-rs-cli"],
                   cwd=run.ROOT, check=True)
    return run.ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "release/synth-rs"


def main():
    os.environ["LC_ALL"] = "C"
    manifest, files = corpus.load()
    binary = build()
    (run.ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="compat.", dir=run.ROOT / "build"))
    print(f"Artifacts: {work}", flush=True)
    for name in ("educational.lib", "educational.v"):
        shutil.copyfile(run.ROOT / "examples/techlib" / name, work / name)
    report = dict(revision=run.output("git", "rev-parse", "HEAD"),
                  compiler_changes=run.output("git", "status", "--short", "--", "crates",
                                              "Cargo.toml", "Cargo.lock"),
                  rustc=run.output("rustc", "-V"), iverilog=run.output("iverilog", "-V").splitlines()[0],
                  yosys=run.output("yosys", "-V"),
                  formal_sha256=run.digest(Path(formal_m12.__file__)),
                  vvp=run.output("vvp", "-V").splitlines()[0], cli_sha256=run.digest(binary),
                  manifest_sha256=run.digest(corpus.MANIFEST), runner_sha256=run.digest(Path(__file__)),
                  library_sha256=run.digest(work / "educational.lib"),
                  models_sha256=run.digest(work / "educational.v"), timeout_s=corpus.TIMEOUT, cases={})
    bad = False
    for case in manifest["cases"]:
        key, top = case["project"], case["top"]
        folder = work / top
        for f in case["sources"] + manifest["projects"][key]["notices"]:
            path = folder / f
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(files[f"{key}/{f}"])
        result = invoke(folder, [os.path.relpath(binary, folder), "--profile", "-p", flow(case)])
        mapped = folder / "mapped.v"
        row = dict(inputs={f: run.digest(folder / f) for f in case["sources"]}, native=result)
        report["cases"][top] = row
        try:
            row.update(classify(case, result, mapped.exists()))
            if row["status"] == "mapped":
                row.update(mapped_sha256=run.digest(mapped), mapped_verilog=mapped.read_text())
                if top in BENCHES:
                    row["simulation"] = simulate(folder, case)
                    row["formal"] = invoke(folder, formal_m12.command(case))
                    failures = []
                    if not row["simulation"]["passed"]:
                        failures.append("simulation")
                    if not formal_m12.passed(row["formal"]):
                        failures.append("formal")
                    if failures:
                        bad = True
                        row["error"] = "failed " + " and ".join(failures)
                else:
                    row["error"] = "missing simulation bench"
                    bad = True
            else:
                # A known frontend rejection is a measurement. A regression
                # on a mapped control or a later stage failure must fail the run.
                frontend = (row["status"] in ("unsupported", "syntax")
                            and row["first_failure"] == "synth -top " + top)
                multi = row["status"] == "multiple_sources" and len(case["sources"]) > 1
                bad |= top in MAPPINGS or not (frontend or multi)
        except ValueError as exc:
            row.update(status="invalid_evidence", error=str(exc))
            bad = True
        print(top, row["status"], row.get("error", ""), flush=True)
        (work / "native.json").write_text(json.dumps(report, indent=2) + "\n")
    return int(bad)


if __name__ == "__main__":
    raise SystemExit(main())
