"""Replay the pinned R75 tree with shared proof limits and two negative controls."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from time import perf_counter_ns

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent/"r75"))
from run import CLI, LIB, classify, current_results, inventory, prepare
from sim import simulate, testbench

NAME = "prim_max_tree"


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def case():
    return next(c for c in inventory() if c["id"] == NAME)


def oracle(tree):
    # Inputs are concatenated in manifest order, with source 0 in the low byte.
    tb, count = testbench(tree)
    samples = []
    for vector in re.findall(r"= 290'h([0-9a-f]+);", tb):
        packed = int(vector, 16)
        valid = packed & 0xffffffff
        values = [(packed >> (32+8*i)) & 255 for i in range(32)]
        enabled = [i for i in range(32) if valid & (1 << i)]
        best = max(enabled, key=values.__getitem__, default=0)
        samples.append(f"{values[best]:08b}{best:05b}{int(bool(valid))}")
    if len(samples) != count or count != 420:
        raise ValueError("unexpected vector inventory")
    return dict(vectors=count, sha256=sha256("\n".join(samples).encode()).hexdigest())


def measure(work, binary, script, expected, success):
    target = work/"mapped.v"
    target.unlink(missing_ok=True)
    with (work/"stdout").open("w") as out, (work/"stderr").open("w") as err:
        start = perf_counter_ns()
        with subprocess.Popen([binary, "--trace", "-p", script], cwd=work, stdout=out, stderr=err) as proc:
            _, status, usage = os.wait4(proc.pid, 0)
            elapsed = perf_counter_ns()-start
            proc.returncode = os.waitstatus_to_exitcode(status)
    stdout = (work/"stdout").read_text()
    stderr = (work/"stderr").read_text()
    result = classify("slang", proc.returncode, stderr, stdout)
    if success:
        if result["stages"]["proof"] != "pass" or digest(target) != expected["mapped_sha256"]:
            raise ValueError("missing verified netlist")
    elif (result["stages"]["proof"] != "unknown" or target.exists()
          or "max_learned_literals exhausted" not in stderr):
        raise ValueError("expected learned literal exhaustion before publication")
    span, = [s.split() for s in stderr.splitlines() if " proof.word " in s]
    bits, partitions, reused, queries, decisions, conflicts, search = map(int, span[7:])
    if success:
        literals = int(re.search(r"learned_literals (\d+)/", stdout)[1])
    else:
        literals = int(re.search(r"Stats .*learned_literals: (\d+)", stderr)[1])
    return dict(wall_ns=elapsed, rss_kib=usage.ru_maxrss, word_ns=int(span[5])-int(span[4]),
                search_ns=search, bits=bits, partitions=partitions, reused=reused, queries=queries,
                decisions=decisions, conflicts=conflicts, learned_literals=literals,
                proof=result["stages"]["proof"], diagnostic=result.get("diagnostic"))


def mutation(work, tree):
    text = (work/"mapped.v").read_text()
    bad, n = re.subn(r"(?m)^  \\NAND2 (?=.*\.\\Y \(\\max_valid_o \))", r"  \\AND2 ", text)
    if n != 1:
        raise ValueError("expected a single NAND2 driving max_valid_o")
    (work/"mutant.v").write_text(bad)
    models = LIB.with_suffix(".v")
    # A single invalid-input vector suffices to falsify the equivalence claim.
    script = (f"read_verilog {models} mapped.v; rename {NAME} gold; "
              f"read_verilog mutant.v; rename {NAME} bad; "
              "miter -equiv -flatten gold bad m; hierarchy -top m; opt; "
              "sat -prove trigger 0 -set in_values_i 0 -set in_valid_i 0 -show trigger")
    log = subprocess.check_output(["yosys", "-p", script], cwd=work, text=True, timeout=90)
    (work/"mutation.log").write_text(log)
    if "SAT proof finished - model found: FAIL!" not in log:
        raise ValueError("mutated output escaped SAT control")
    mutant = work/"mutation"
    mutant.mkdir()
    simulate(tree, mutant, [models, work/"mutant.v"])
    first = next(s for s in (mutant/"gates.log").read_text().splitlines() if s.startswith("VECTOR "))
    if first != "VECTOR "+"0"*13+"1":
        raise ValueError("simulation did not replay the counterexample")
    return dict(sha256=digest(work/"mutant.v"), values=0, valid=0, expected=0,
                observed=1, verdict="SAT", replay=first)


def qualify(work, before):
    tree = case()
    files, flags = prepare(tree, work)
    expected = current_results()[NAME]["results"]["slang"]
    args = " ".join(f"{f[:2]} {f[2:]}" for f in flags)
    start = (f"read_liberty {LIB}; read_verilog {files[0]}; "
             f"synth -frontend slang -top {NAME} {args}; ")
    finish = "bitblast; stat; aig; techmap 2; write_verilog mapped.v; equiv"
    script = start+finish
    limited = measure(work, CLI, start+"sat_limits 1000000 100000 1; "+finish, expected, False)
    samples = []
    controls = []
    for _ in range(3 if before else 1):
        if before:
            controls.append(measure(work, before, script, expected, False))
        samples.append(measure(work, CLI, script, expected, True))
    source = simulate(tree, work, flags+files, source=True)
    gates = simulate(tree, work, [LIB.with_suffix(".v"), "mapped.v"])
    if not source == gates == oracle(tree) == expected["simulation"]:
        raise ValueError("source, mapped and independent maximum disagree")
    data = dict(script=script.replace(str(LIB), "examples/techlib/educational.lib"),
                manifest=digest(HERE.parent/"r75/manifest.json"), source=digest(work/files[0]),
                library=digest(LIB), binary=digest(CLI), prior_binary=digest(before) if before else None,
                cpu=next(s.split(":")[1].strip() for s in Path("/proc/cpuinfo").read_text().splitlines()
                         if s.startswith("model name")), before=controls, after=samples, limited=limited,
                mapped=digest(work/"mapped.v"), simulation=source, mutation=mutation(work, tree),
                transcript=(work/"stdout").read_text().splitlines()[2:])
    (work/"results.json").write_text(json.dumps(data, indent=2)+"\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("--before", type=Path)
    args = parser.parse_args()
    qualify(args.work.resolve(), args.before.resolve() if args.before else None)
