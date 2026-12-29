"""Replay the 64-bit priority encoder at 600 ps on P10 and P11."""
import argparse
import json
from pathlib import Path
import re

import corpus
import qor
import real
import run


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="P10 release CLI")
    parser.add_argument("suite", type=Path, help="fresh P11 real.py results directory")
    parser.add_argument("--sta", default="sta")
    args = parser.parse_args()
    sta = str(Path(args.sta).resolve()) if "/" in args.sta else args.sta
    suite = args.suite.resolve()
    report = json.loads((suite / "report.json").read_text())
    previous = json.loads(Path(__file__).with_name("parity-reference.json").read_text())
    if (run.digest(args.baseline) != previous["cli"] or run.digest(qor.CLI) != report["cli"]
            or run.digest(suite / "cells.lib") != qor.LIB_HASH
            or run.output(sta, "-version") != report["sta"]):
        parser.error("expected P10 baseline, current CLI and same library and STA version as suite")

    top = "priority_encoder"
    manifest, files = corpus.load()
    case = next(c for c in manifest["cases"] if c["top"] == top)
    source = b"\n".join(files[case["project"]+"/"+p] for p in case["sources"]).decode()

    def prepare(folder, _, width):
        n, suffix = real.wrapper(top, width)
        sizes = qor.prepare_rtl(folder, width, {"a": width}, n, source+suffix)
        for name in ("test.sdc", "sta.tcl"):
            path = folder / name
            text, count = re.subn(r"-period 1 ", "-period 0.6 ", path.read_text())
            corpus.require(count == 1, "expected one clock")
            path.write_text(text)
        return sizes

    for row in report["rows"]:
        if row["flow"] == "auto":
            folder = suite / f"{row['family']}-{row['width']}-auto"
            log = (folder / "synthesis.log").read_text()
            row["predecode"] = [dict(trials=int(n), changes=int(m)) for n, m in
                                re.findall(r"^predecode: trials (\d+) changes (\d+)$", log, re.M)]

    tight = []
    for version, binary in (("p10", args.baseline.resolve()), ("p11", qor.CLI)):
        flows = {"auto": [str(binary), *real.FLOWS["auto"][1:]]}
        row = qor.trial(suite, sta, top+"-"+version, 64, "auto", flows,
                        prepare, slang=True)
        row.update(family=top, cli=run.digest(binary), period_ns=0.6)
        log = (suite / f"{top}-{version}-64-auto/synthesis.log").read_text()
        row["candidate_slack_ns"] = [float(s) for s in re.findall(r"worst setup slack ([-.\d]+) ns", log)]
        tight.append(row)
    report["tight"] = tight
    (suite / "predecode.json").write_text(json.dumps(report, indent=2, allow_nan=False)+"\n")
    corpus.require(tight[0]["status"] == "synthesis_error" and "E_MAP" in tight[0]["reason"]
                   and tight[0]["candidate_slack_ns"] and max(tight[0]["candidate_slack_ns"]) < 0
                   and tight[1]["status"] == "ok" and tight[1]["delay_ns"] <= 0.6,
                   "unexpected 600 ps result")


if __name__ == "__main__":
    main()
