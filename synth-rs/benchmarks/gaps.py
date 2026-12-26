#!/usr/bin/env python3
"""M12 diagnostic-only experiments. Never substitute these sources into native results."""

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import tempfile

import compat
import corpus
from corpus import require
import run

# Independent small examples of each first blocker and a few later ones.
WIRE = "module dut(input wire a, output wire y); assign y = a; endmodule\n"
REDUCTIONS = {
    "default_nettype": ["`default_nettype none\n" + WIRE],
    "resetall": ["`resetall\n" + WIRE],
    "ifdef": ["`ifdef DEBUG\n`endif\n" + WIRE],
    "clog2": ["module dut(output wire y); assign y = $clog2(2); endmodule\n"],
    "always": ["module dut(input clk, d, output reg q); always @(posedge clk) q <= d; endmodule\n"],
    "multiple_sources": ["module child(input a, output y); assign y = a; endmodule\n",
                         "module dut(input a, output y); child u(a, y); endmodule\n"],
    "wire_logic": [WIRE.replace("input wire", "input wire logic")],
    "replication": ["module dut(input a, output [1:0] y); assign y = {2{a}}; endmodule\n"],
    "division": ["module dut(output y); assign y = 2/2; endmodule\n"],
    "power": ["module dut(output y); assign y = 1**2; endmodule\n"],
    "initializer": ["module dut(output y); reg a = 0; assign y = a; endmodule\n"],
    "error_task": ['module dut; if (0) $error("disabled"); endmodule\n'],
}


def blocker(error, files):
    if not error:
        return None
    if error["code"] == "E_CLI" and error["message"] == "only one read_verilog is allowed per session":
        return "multiple_sources"
    loc = error["location"]
    if loc:
        line = files[loc["path"]].splitlines()[loc["line"] - 1]
        token = line[loc["column"] - 1:]
        for prefix, group in (("`default_nettype", "default_nettype"), ("`resetall", "resetall"),
                              ("`ifdef", "ifdef"), ("$clog2", "clog2"), ("$error", "error_task"),
                              ("always ", "always"), ("**", "power"), ("/", "division")):
            if token.startswith(prefix):
                return group
        if token.startswith("logic") and line[:loc["column"] - 1].rstrip().endswith("wire"):
            return "wire_logic"
    if error["message"] == "replication is unsupported":
        return "replication"
    if error["message"] == "declaration initializers are unsupported":
        return "initializer"
    return "other"


def variants(case, sources):
    # Cumulative, ordered edits. Keep original lines for diagnostics. No
    # equivalence claim, even where the edits look harmless at defaults.
    text = "\n".join(sources.values())
    if len(sources) > 1:
        yield "join_files", text
    edits = [
        ("remove_resetall", "`resetall", ""),
        ("remove_default_nettype", "`default_nettype none", ""),
        ("wire_only", "wire logic", "wire"),
    ]
    special = {
        "cc_onehot": ("default_clog2", "$clog2(Width)", "2"),
        "cc_popcount": ("default_clog2", "$clog2(InputWidth+1)", "9"),
        "sqrt_int": ("default_clog2", "$clog2(ITER)", "2"),
        "cc_edge_propagator_tx": ("clock_first_ff", "always @(negedge rst_ni or posedge clk_i)",
                                  "always_ff @(posedge clk_i or negedge rst_ni)"),
        "uart_tx": ("clocked_ff", "always @(posedge clk)", "always_ff @(posedge clk)"),
        "lfsr": ("default_fill", "{LEN{1'b0}}", "8'b0"),
        "uart_baud": ("default_fill", "{CNT_W+4{1'b0}}", "28'b0"),
    }
    top = case["top"]
    if top == "picorv32":
        return  # Do not strip conditional compilation from a processor.
    if top in special:
        edits.append(special[top])
    for name, before, after in edits:
        if before in text:
            text = text.replace(before, after)
            if name == "default_fill":
                text = text.replace("{LEN{1'b1}}", "8'hff").replace("{CNT_W{1'b0}}", "24'b0")
            yield name, text


def probe(folder, binary, top, texts):
    folder.mkdir(parents=True)
    files = {f"part{i}.sv": text for i, text in enumerate(texts)}
    for path, text in files.items():
        (folder / path).write_text(text)
    reference = compat.invoke(folder, ["iverilog", "-g2012", "-gstrict-expr-width",
                                       "-tnull", "-s", top, *files])
    require(reference["exit_code"] == 0, f"{folder}: {reference['stderr']}")
    script = "".join(f"read_verilog {path}; " for path in files) + "synth -top " + top
    result = compat.invoke(folder, [os.path.relpath(binary, folder), "-p", script])
    error = compat.diagnostic(result["stderr"])
    if result["exit_code"] == 0:
        require(not error and f"synth: validated word netlist for '{top}'" in result["stdout"],
                "missing word validation")
    else:
        require(result["exit_code"] == 1 and error, f"unexpected probe failure {result}")
    return dict(inputs={p: run.digest(folder / p) for p in files}, reference=reference,
                compiler=result, blocker=blocker(error, files))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native", type=Path, help="native.json from compat.py for this compiler")
    args = parser.parse_args()
    os.environ["LC_ALL"] = "C"
    manifest, files = corpus.load()
    native = json.loads(args.native.read_bytes())
    binary = compat.build()
    require(native["cli_sha256"] == run.digest(binary)
            and native["manifest_sha256"] == run.digest(corpus.MANIFEST), "mismatched native run")
    (run.ROOT / "build").mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="gaps.", dir=run.ROOT / "build"))
    print(f"Artifacts: {work}")
    report = dict(native_sha256=run.digest(args.native), runner_sha256=run.digest(Path(__file__)),
                  reductions={}, cases={})
    for name, texts in REDUCTIONS.items():
        row = probe(work / "reductions" / name, binary, "dut", texts)
        report["reductions"][name] = row
        print(name, row["blocker"])
    require(set(native["cases"]) == {c["top"] for c in manifest["cases"]}, "incomplete native run")
    counts = Counter()
    for case in manifest["cases"]:
        top = case["top"]
        entry = native["cases"][top]
        sources = {path: files[case["project"] + "/" + path].decode() for path in case["sources"]}
        require(entry["inputs"] == {p: hashlib.sha256(s.encode()).hexdigest()
                                    for p, s in sources.items()}, "changed inputs")
        measured = compat.classify(case, entry["native"], "mapped_verilog" in entry)
        require(all(entry[k] == v for k, v in measured.items()), f"changed verdict for {top}")
        if entry["status"] == "mapped":
            continue
        if entry["first_failure"] and entry["first_failure"].split()[0] not in ("read_verilog", "synth"):
            # Source edits cannot diagnose a downstream proof or mapping failure.
            stage = entry["first_failure"]
            counts[stage] += 1
            report["cases"][top] = dict(first=stage, variants={})
            print(top, stage, entry["status"])
            continue
        first = blocker(entry["diagnostic"], sources)
        require(first, f"missing diagnostic for {top}")
        counts[first] += 1
        trials = {}
        for name, text in variants(case, sources):
            trials[name] = probe(work / top / name, binary, top, [text])
        report["cases"][top] = dict(first=first, variants=trials)
        print(top, first, [(k, v["blocker"]) for k, v in trials.items()])
    report["first_counts"] = dict(counts.most_common())
    (work / "gaps.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
