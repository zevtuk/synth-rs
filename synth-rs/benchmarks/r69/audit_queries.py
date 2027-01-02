"""Compare ordered M10 query records including each remaining SAT budget."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from measure_lift import CLI, FLAGS, digest, prepare, save


def normalize(log):
    rows = []
    queries = 0
    pending = None
    for line in log.splitlines():
        fields = line.split()
        tag = fields[0]
        if tag == "M10_PASS" and pending is None and fields[-1] == "ok":
            clock = 3
        elif tag == "M10_SAT" and pending is None and fields[3] in ("SAT", "UNSAT"):
            clock = 4
            pending = fields[1:3]
            queries += 1
        elif tag == "M10_PROP" and pending == fields[1:3]:
            clock = 3
            pending = None
        else:
            raise ValueError(line)
        if not fields.pop(clock).isdecimal():
            raise ValueError("invalid timer")
        rows.append(" ".join(fields))
    if pending or not queries:
        raise ValueError("incomplete SAT profile")
    return queries, "\n".join(rows).encode()


def audit(work, name, folder, original):
    scripts, outputs = prepare(work, name, None)
    with gzip.open(folder / (name + ".json.gz")) as f:
        case = json.load(f)
    if scripts["1"] != case["command"]:
        raise ValueError("script changed")
    reference = None
    result = {}
    for mode, flags in FLAGS.items():
        binary = original if mode == "original" else CLI
        for path in outputs:
            (work / path).unlink(missing_ok=True)
        p = subprocess.run([binary, *flags, "--profile", "-p", scripts["1"]], cwd=work,
                           check=True, capture_output=True, timeout=300)
        hashes = {path:digest(work / path) for path in outputs}
        hashes["stdout"] = hashlib.sha256(p.stdout).hexdigest()
        if hashes != case["samples"][0]["hashes"]:
            raise ValueError("profiled artifacts differ")
        count, rows = normalize(p.stderr.decode())
        if reference is not None and reference != rows:
            raise ValueError(f"ordered queries differ for {name} {mode}")
        reference = rows
        result[mode] = dict(queries=count, ordered_sha256=hashlib.sha256(rows).hexdigest())
        print(name, mode, count, result[mode]["ordered_sha256"], flush=True)
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("folder", type=Path)
    p.add_argument("--original", required=True, type=Path)
    args = p.parse_args()
    host = json.loads((args.folder / "host.json").read_text())
    if digest(CLI) != host["optimized"] or digest(args.original) != host["original"]:
        p.error("use the same two builds as measure_lift.py")
    result = {}
    for name in ("default", "icache"):
        with TemporaryDirectory() as tmp:
            result[name] = audit(Path(tmp), name, args.folder, args.original.resolve())
    save(args.folder / "queries.json", result)


if __name__ == "__main__":
    main()
