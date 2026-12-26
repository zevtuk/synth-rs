"""Measure first native word-stage blockers on the frozen M12 inputs."""
import json
import os
from pathlib import Path
import tempfile

import compat
import corpus
import run


def main():
    manifest, files = corpus.load()
    binary = compat.build()
    (run.ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="probe.", dir=run.ROOT / "build"))
    print(work)
    report = dict(cli_sha256=run.digest(binary), manifest_sha256=run.digest(corpus.MANIFEST), cases={})
    for case in manifest["cases"]:
        top = case["top"]
        folder = work / top
        for f in case["sources"] + manifest["projects"][case["project"]]["notices"]:
            path = folder / f
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(files[case["project"] + "/" + f])
        script = "".join(f"read_verilog {s}; " for s in case["sources"]) + "synth -top " + top
        result = compat.invoke(folder, [os.path.relpath(binary, folder), "-p", script])
        error = compat.diagnostic(result["stderr"])
        corpus.require(result["exit_code"] == (1 if error else 0), str(result))
        if not error:
            corpus.require(f"validated word netlist for '{top}'" in result["stdout"], top)
        report["cases"][top] = result
        if top not in compat.MAPPINGS or error:
            print(top, result["stderr"].strip() or "validated")
    (work / "word.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
