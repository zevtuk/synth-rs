"""Offline source qualification and two-frontend, proof-gated compatibility matrix."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import shutil
import subprocess
import zipfile

from sim import simulate, testbench

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CLI = ROOT/"target/release/synth-rs"
LIB = ROOT/"examples/techlib/educational.lib"
FRONTS = ("native", "slang")
STAGES = ("profile", "parse", "elaboration", "import", "lowering", "mapping", "simulation", "proof")


def inventory():
    data = json.loads((HERE/"manifest.json").read_text())
    features = json.loads((ROOT.parent/"docs/synth-rs/FEATURES.json").read_text())["features"]
    for path, digest in data["local_sha256"].items():
        if sha256((ROOT/path).read_bytes()).hexdigest() != digest:
            raise ValueError("changed local input "+path)
    pins = {}
    for project, spec in data["projects"].items():
        if not re.fullmatch("[0-9a-f]{40}", spec["revision"]) or not spec["license"]:
            raise ValueError(project)
        for name, expected in spec["sha256"].items():
            path = project+"/"+name
            if Path(path).is_absolute() or ".." in Path(path).parts:
                raise ValueError(path)
            pins[path] = expected
    with zipfile.ZipFile(HERE/"sources.zip") as archive:
        if sorted(archive.namelist()) != sorted(pins):
            raise ValueError("archive inventory changed")
        for name, expected in pins.items():
            if sha256(archive.read(name)).hexdigest() != expected:
                raise ValueError(name)
    ids = set()
    for case in data["cases"]:
        if (case["id"] in ids or not case["features"] or set(case["features"])-features.keys()
                or not set(case["files"]) <= data["projects"][case["project"]]["sha256"].keys()):
            raise ValueError(case)
        ids.add(case["id"])
    return data["cases"]


def prepare(case, folder):
    folder.mkdir(parents=True)
    with zipfile.ZipFile(HERE/"sources.zip") as archive:
        for path in archive.namelist():
            project, name = path.split("/", 1)
            if project == case["project"]:
                target = folder/name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(archive.read(path))
    files = list(case["files"])
    if "wrapper" in case:
        files.append(case["wrapper"])
        shutil.copyfile(HERE/case["wrapper"], folder/case["wrapper"])
    options = []
    for key, flag in (("includes", "-I"), ("define", "-D")):
        if key in case:
            options.append(flag+case[key])
    with (folder/"lint.log").open("w") as log:
        subprocess.run(["verilator", "--lint-only", "-Wno-fatal", "--top-module", case["top"],
                        *options, *files], cwd=folder, stdout=log, stderr=subprocess.STDOUT,
                       check=True, timeout=90)
    return files, options


def classify(front, status, stderr, stdout):
    spans = [line.split()[6] for line in stderr.splitlines() if line.startswith("R66_V1 ")]
    stages = dict.fromkeys(STAGES, "blocked")
    if "frontend" not in spans:
        raise ValueError(stderr[-800:])
    error = next((s[7:].strip() for s in stderr.splitlines() if s.startswith("error: ")), "")
    result = {"stages": stages}
    if status == 0:
        if not {"rtl.validate", "word.lower", "bitblast", "aig", "techmap", "write_verilog",
                "equiv"} <= set(spans) or "active mapped proof Equivalent (UNSAT)" not in stdout:
            raise ValueError("missing stage or mapped proof")
        stages.update(dict.fromkeys(STAGES, "pass"))
        stages["simulation"] = "untested"
        return result
    if status is None:
        # Trace records are emitted at span exit. Never credit unfinished work.
        stages.update(dict.fromkeys(STAGES[:5], "pass"))
        if "write_verilog" in spans:
            stages["mapping"] = "pass"
            stages["proof"] = "timeout"
            message = "wall timeout after export during equiv"
        elif "aig" in spans:
            stages["mapping"] = "timeout"
            message = "wall timeout during mapping"
        elif "bitblast" in spans and "aig.build" in spans:
            stages["proof"] = "timeout"
            message = "wall timeout after aig.build, before aig completed"
        else:
            raise ValueError("unclassified timeout: "+str(spans[-8:]))
        return dict(result, diagnostic=message)
    if status != 1 or not error or "E_CLI" in error or "E_IO" in error:
        raise ValueError(stderr[-800:])
    if re.search(r"E_LIMIT: bitblast verification: (?:partition \d+: )?SAT unknown:", error):
        if "proof.word" not in spans or "aig" in spans:
            raise ValueError(error)
        stages.update(dict.fromkeys(STAGES[:5], "pass"))
        stages["proof"] = "unknown"
        return dict(result, diagnostic=error.split("; Limits")[0])
    if front == "slang" and "slang.compile" not in spans:
        failed = "profile"
    elif front == "native" and "rtl.validate" not in spans:
        failed = "parse"
    elif "E_SLANG:" in error:
        # A new compiler diagnostic needs review to separate syntax from binding.
        raise ValueError(error)
    elif "word.lower" not in spans:
        # Native builds the design during elaboration. Its finish() checks
        # the resulting IR. Only the reviewed builder diagnostic is classified.
        if front == "native" and "dynamic packed write" not in error:
            raise ValueError(error)
        failed = "elaboration" if front == "native" else "import"
    elif "bitblast" not in spans:
        failed = "lowering"
    else:
        raise ValueError("unclassified downstream failure: "+error)
    stages.update(dict.fromkeys(STAGES[:STAGES.index(failed)], "pass"))
    stages[failed] = "rejected"
    return dict(result, diagnostic=error)


def synthesize(case, folder, files, options, front):
    script = ["read_liberty "+str(LIB)] + ["read_verilog "+f for f in files]
    args = [v for flag in options for v in (flag[:2], flag[2:])] if front == "slang" else []
    script += [" ".join(["synth", "-frontend", front, "-top", case["top"], *args]),
               "bitblast", "aig", "techmap 2", "write_verilog mapped.v", "equiv"]
    mapped = folder/"mapped.v"
    mapped.unlink(missing_ok=True)
    with (folder/(front+".stderr")).open("w") as err, (folder/(front+".stdout")).open("w") as out:
        try:
            status = subprocess.run([CLI, "--trace", "-p", "; ".join(script)], cwd=folder,
                                    stdout=out, stderr=err, timeout=case.get("timeout", 90)).returncode
        except subprocess.TimeoutExpired:
            status = None
    row = classify(front, status, Path(err.name).read_text(), Path(out.name).read_text())
    if mapped.exists() != (row["stages"]["mapping"] == "pass"):
        raise ValueError("unexpected export state")
    if mapped.exists():
        row["mapped_sha256"] = sha256(mapped.read_bytes()).hexdigest()
        mapped.rename(folder/(front+".v"))
    return row


def upstream_oracle(case):
    # Yosys tests/verilog/lhs_concat_dynamic.ys proves each output high.
    # Icarus uses the updated selector. Keep source simulation explicitly absent.
    if case["id"] == "lhs_concat_dynamic":
        count = testbench(case)[1]
        return dict(vectors=count, sha256=sha256(b"\n".join([b"11111"] * count)).hexdigest())
    return None


def measure(case, folder, fronts):
    files, options = prepare(case, folder)
    rows = {front: synthesize(case, folder, files, options, front) for front in fronts}
    oracle = upstream_oracle(case)
    reference = oracle
    for front, row in rows.items():
        if row["stages"]["mapping"] != "pass":
            continue
        if not case["outputs"]:
            raise ValueError("add simulation vectors for newly supported "+case["id"])
        if reference is None:
            reference = simulate(case, folder, options+files, source=True)
        gates = simulate(case, folder, [LIB.with_suffix(".v"), front+".v"])
        (folder/"gates.log").rename(folder/(front+".sim"))
        if oracle:
            row["oracle"] = "Yosys lhs_concat_dynamic.ys"
        row["simulation"] = gates
        row["stages"]["simulation"] = "pass" if gates == reference else "mismatch"
    return dict(lint="pass", source=None if oracle else reference, results=rows)


def current_results():
    """Keep the measured R75 baseline intact when a later milestone fixes a row."""
    data = json.loads((HERE/"reference.json").read_text())
    for name, changes in json.loads((HERE/"updates.json").read_text()).items():
        if "source" in changes:
            source = changes.pop("source")
            if data[name]["source"] is not None or not any(
                    row.get("simulation") == source for row in changes.values()):
                raise ValueError(f"unsupported source update {name}")
            data[name]["source"] = source
        for front, result in changes.items():
            if front not in FRONTS or result == data[name]["results"][front]:
                raise ValueError(f"invalid update {name}/{front}")
            data[name]["results"][front] = result
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--native", action="store_true")
    parser.add_argument("--check", action="store_true", help="compare against reviewed results")
    parser.add_argument("--skip-stress", action="store_true", help="omit the long population-count case")
    args = parser.parse_args()
    fronts = FRONTS[:1] if args.native else FRONTS
    expected = current_results() if args.check else {}
    cases = inventory()
    if args.check and set(expected) != {c["id"] for c in cases}:
        raise ValueError("reference inventory differs")
    args.out.mkdir(parents=True)
    results = {}
    for case in cases:
        name = case["id"]
        skipped = args.skip_stress and "timeout" in case
        if skipped:
            row = dict(lint="untested", source=None, results={})
        else:
            row = measure(case, args.out/name, fronts)
        for front in FRONTS:
            row["results"].setdefault(front, {"stages": dict.fromkeys(STAGES, "untested")})
        results[name] = row
        (args.out/"results.json").write_text(json.dumps(results, indent=2)+"\n")
        print(name, *(next((s+"="+v for s,v in r["stages"].items()
                            if v not in ("pass","blocked")), "pass")
                      for r in row["results"].values()), flush=True)
        if skipped:
            continue
        if args.check:
            if row["source"] is not None and row["source"] != expected[name]["source"]:
                raise ValueError("source simulation changed for "+name)
            for front in fronts:
                if row["results"][front] != expected[name]["results"][front]:
                    raise ValueError(f"changed result for {name}/{front}")
        if any(r["stages"]["simulation"] == "mismatch" for r in row["results"].values()):
            raise ValueError("simulation mismatch on "+name)


if __name__ == "__main__":
    main()
