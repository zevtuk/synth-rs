#!/usr/bin/env python3
"""Verify, reacquire or reference-elaborate the frozen M12 RTL corpus."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

import run

DIRECTORY = run.ROOT / "benchmarks/external"
MANIFEST = DIRECTORY / "manifest.json"
ARCHIVE = DIRECTORY / "sources.zip"
TIMEOUT = 60


def require(ok, message):
    if not ok:
        raise ValueError(message)


def identifier(value):
    return re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", value)


def inventory(manifest):
    """Return the exact archive members. Only repository-relative paths are valid."""
    require(manifest["schema"] == 1, "unknown corpus schema")
    projects = manifest["projects"]
    expected = {}
    selected = {}
    for key, p in projects.items():
        require(identifier(key) and re.fullmatch(r"[\w.-]+/[\w.-]+", p["repository"])
                and re.fullmatch(r"[a-f0-9]{40}", p["revision"]), f"invalid pin for {key}")
        require(p["license"] in ("MIT", "ISC", "SHL-0.51")
                and {"COPYING", "LICENSE"}.intersection(p["notices"]), f"missing license for {key}")
        selected[key] = set(p["notices"])
        for path, digest in p["sha256"].items():
            require(all(re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]*", s)
                        for s in path.split("/")), f"unsafe path {path}")
            require(re.fullmatch(r"[a-f0-9]{64}", digest), f"invalid digest for {path}")
            expected[f"{key}/{path}"] = digest

    tops = set()
    for case in manifest["cases"]:
        key, top, sources = case["project"], case["top"], case["sources"]
        require(key in projects and identifier(top) and top not in tops, f"invalid top {top}")
        require(case["kind"] in ("comb", "seq") and case["exercise"], f"invalid case {top}")
        require(sources and len(set(sources)) == len(sources)
                and all(s.endswith((".v", ".sv")) for s in sources), f"invalid sources for {top}")
        tops.add(top)
        selected[key].update(sources)
    require(set(manifest["smoke_tops"]) <= tops, "unknown smoke top")
    for key, paths in selected.items():
        require(paths == projects[key]["sha256"].keys(), f"incomplete inventory for {key}")
    return expected


def verify(name, data, expected):
    require(hashlib.sha256(data).hexdigest() == expected[name], f"hash mismatch for {name}")


def load(archive=ARCHIVE):
    manifest = json.loads(MANIFEST.read_bytes())
    expected = inventory(manifest)
    with zipfile.ZipFile(archive) as z:
        require(sorted(z.namelist()) == sorted(expected), "unexpected, duplicate or missing member")
        files = {name: z.read(name) for name in expected}
    for name, data in files.items():
        verify(name, data, expected)
    return manifest, files


def acquire(work):
    """Fetch only pinned revisions. Never check out or execute upstream scripts."""
    manifest = json.loads(MANIFEST.read_bytes())
    expected = inventory(manifest)
    files = {}
    for key, p in manifest["projects"].items():
        git = ["git", "--git-dir", str(work / (key + ".git"))]
        subprocess.run([*git, "init", "--bare", "-q"], check=True)
        url = "https://github.com/" + p["repository"] + ".git"
        subprocess.run([*git, "fetch", "-q", "--no-tags", "--depth=1", url, p["revision"]],
                       check=True, timeout=120)
        for path in p["sha256"]:
            name = f"{key}/{path}"
            data = subprocess.check_output([*git, "cat-file", "blob", p["revision"] + ":" + path])
            verify(name, data, expected)
            files[name] = data
        print("Verified", p["repository"], p["revision"], flush=True)
    archive = work / ARCHIVE.name
    with zipfile.ZipFile(archive, "x") as z:
        for name in sorted(files):
            z.writestr(zipfile.ZipInfo(name), files[name], compress_type=zipfile.ZIP_DEFLATED)
    return archive


def reference(work, manifest, files):
    report = dict(manifest_sha256=run.digest(MANIFEST),
                  iverilog=run.output("iverilog", "-V").splitlines()[0],
                  timeout_s=TIMEOUT, cases={})
    for case in manifest["cases"]:
        top, key = case["top"], case["project"]
        folder = work / top
        for path in case["sources"] + manifest["projects"][key]["notices"]:
            target = folder / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(files[f"{key}/{path}"])
        command = ["iverilog", "-g2012", "-gstrict-expr-width", "-tnull", "-s", top,
                   *case["sources"]]
        proc = subprocess.run(command, cwd=folder, timeout=TIMEOUT, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT)
        (folder / "reference.log").write_bytes(proc.stdout)
        report["cases"][top] = dict(command=command, exit_code=proc.returncode,
                                    diagnostics=proc.stdout.decode())
        print(top, proc.returncode, flush=True)
    (work / "reference.json").write_text(json.dumps(report, indent=2) + "\n")
    require(all(r["exit_code"] == 0 for r in report["cases"].values()), "reference failure")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fetch", action="store_true", help="rebuild from upstream pins in build/")
    parser.add_argument("--reference", action="store_true", help="elaborate each top with Icarus")
    args = parser.parse_args()
    os.environ["LC_ALL"] = "C"
    if args.fetch or args.reference:
        (run.ROOT / "build").mkdir(exist_ok=True)
        work = Path(tempfile.mkdtemp(prefix="corpus.", dir=run.ROOT / "build"))
        print(f"Artifacts: {work}", flush=True)
    manifest, files = load(acquire(work) if args.fetch else ARCHIVE)
    print(f"Verified {len(files)} files for {len(manifest['cases'])} tops")
    if args.reference:
        reference(work, manifest, files)


if __name__ == "__main__":
    main()
