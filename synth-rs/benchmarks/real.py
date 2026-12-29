"""P9 paired measurements on every top in the frozen external RTL corpus."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
from pathlib import Path
import re
import shutil
from statistics import median

import compat
import corpus
import formal_m12
import m14
import qor
import run

BENCHES = compat.BENCHES | m14.NEW
LIB = run.ROOT / "examples/techlib"
AUTO = qor.carry_flows()["auto"]
FLOWS = {
    "auto": [*AUTO[:-1], AUTO[-1].replace("synth_auto ", "synth_auto -top dut ")],
    "abc": ["yosys", "-m", "slang", "-p", qor.FLOWS["abc"][-1].replace(
        "read_verilog -sv rtl.sv", "read_slang --top dut rtl.sv").replace(
        "synth -top", "synth -flatten -top").replace("clean;", "clean -purge;")],
}


def matrix(manifest):
    for case in manifest["cases"]:
        if case["kind"] == "seq":
            for flow in ("native", "abc"):
                yield case, None, flow
        else:
            for width in ((3,) if case["top"] == "cc_stream_filter" else (8, 32, 64)):
                for flow in FLOWS:
                    yield case, width, flow


def wrapper(top, w):
    k = w.bit_length() - 1
    if top in ("cc_binary_to_gray", "cc_gray_to_binary"):
        n, body = w, f"#(.Width({w})) u(.a_i(a), .z_o(y));"
    elif top == "cc_onehot":
        n, body = 1, f"#(.Width({w})) u(.d_i(a), .is_onehot_o(y));"
    elif top == "cc_popcount":
        n, body = k+1, f"#(.InputWidth({w})) u(.data_i(a), .popcount_o(y));"
    elif top == "priority_encoder":
        n, body = w+k+1, f"""#(.WIDTH({w})) u(.input_unencoded(a), .output_valid(valid),
 .output_encoded(enc), .output_unencoded(hot));
 assign y = {{valid,enc,hot}};"""
    elif top == "cc_stream_filter":
        n, body = 2, """u(.valid_i(a[0]), .drop_i(a[1]), .ready_i(a[2]),
 .ready_o(ready), .valid_o(valid));
 assign y = {ready,valid};"""
    else:
        raise ValueError(top)
    wires = {"priority_encoder": f"wire valid; wire [{k-1}:0] enc; wire [{w-1}:0] hot;",
             "cc_stream_filter": "wire ready, valid;"}
    return n, f"""
module dut(input wire clk, input wire [{w-1}:0] a, output wire [{n-1}:0] y);
 {wires.get(top, "")}
 {top} {body}
endmodule
"""


def sequential(out, case, flow, sources, prune_state=False, infer_enables=False):
    top = case["top"]
    folder = out / f"{top}-{flow}"
    folder.mkdir()
    for name, data in sources.items():
        (folder / name).parent.mkdir(parents=True, exist_ok=True)
        (folder / name).write_bytes(data)
    row = dict(family=top, width=None, flow=flow, reset_contract=top in m14.QUALIFY)
    script = m14.flow(case)
    if prune_state:
        corpus.require(script.count("dce;") == 1, "missing state pruning insertion point")
        script = script.replace("dce;", "dce; prune_state;")
    if infer_enables:
        corpus.require(script.count("techmap 4;") == 1, "missing enable selection point")
        script = script.replace("techmap 4;", "techmap 4 -infer-enables;")
    cmd = [str(qor.CLI), "-p", script]
    if flow == "abc":
        cmd = ["yosys", "-p", f"read_verilog -sv {' '.join(case['sources'])}; "
               f"synth -top {top} -flatten -noabc; dfflibmap -liberty ../educational.lib; "
               "abc -liberty ../educational.lib; clean; write_verilog -noattr -noexpr mapped.v"]
    try:
        log = qor.invoke(folder, "synthesis", cmd, 60, row)
        if flow == "native" and "active mapped proof Equivalent (UNSAT)" not in log:
            raise qor.Failure("missing_native_proof")
        if flow == "native" and prune_state:
            removed = re.findall(r"^prune_state: removed (\d+) registers, arbitrary state proof Equivalent \(UNSAT\)$", log, re.M)
            if ("prune_state:" in log and len(removed) != 1) or (
                    removed and "bitblast -> projected state (arbitrary start) proof Equivalent (UNSAT)" not in log):
                raise qor.Failure("missing_projection_proof")
            row["removed_registers"] = int(removed[0]) if removed else 0
        if flow == "native" and infer_enables:
            row["enable_candidates"] = [
                dict(mode=mode, extracted=int(count), area=float(area), depth=int(depth))
                for mode, count, area, depth in re.findall(
                    r"^enable candidate: (\w+) extracted (\d+) area ([.\d]+) depth (\d+)$", log, re.M)]
            row["unavailable"] = re.findall(r"^enable candidate: (\w+) unavailable", log, re.M)
            selected = re.search(r"^enable selection: (\w+) area ([.\d]+) -> ([.\d]+)$", log, re.M)
            row["enable_mode"] = selected[1] if selected else "baseline"
            if selected:
                row["baseline_area"] = float(selected[2])
                if not ("normalize_ff: extracted" in log and "identity state, arbitrary start" in log):
                    raise qor.Failure("missing_enable_proof")
        if flow == "native":
            recovery = re.search(r"^sequential recovery: area ([.\d]+) -> ([.\d]+) depth (\d+) -> (\d+)$", log, re.M)
            if recovery:
                row["recovery"] = dict(before=float(recovery[1]), after=float(recovery[2]),
                                       depth_before=int(recovery[3]), depth_after=int(recovery[4]))
        row["mapped"] = run.digest(folder / "mapped.v")
        qor.invoke(folder, "measure", ["yosys", "-p",
                   "read_liberty -lib ../educational.lib; read_verilog mapped.v; "
                   f"hierarchy -check -top {top}; check -assert; "
                   "tee -o stats.json stat -json -liberty ../educational.lib"], 30)
        stats = json.loads((folder / "stats.json").read_text())["modules"]["\\"+top]
        cells = set(re.findall(r"cell\s*\((\w+)\)", (out / "educational.lib").read_text()))
        if (set(stats["num_cells_by_type"]) - cells or not stats.get("sequential_area", 0)
                or not math.isfinite(stats["area"]) or stats["area"] <= 0):
            raise qor.Failure("invalid_mapping")
        row.update(area=stats["area"], cells=stats["num_cells"],
                   sequential_area=stats["sequential_area"], histogram=stats["num_cells_by_type"])
        if top not in BENCHES:
            raise qor.Failure("no_verification_contract")
        bench, count = BENCHES[top]
        directory = run.ROOT / "benchmarks/generated" if top in m14.NEW else corpus.DIRECTORY
        tb = folder / bench
        tb.write_text((directory / bench).read_text().replace("DUT_MODULE", top))
        row["bench"] = run.digest(tb)
        for mode, files in [("source", case["sources"]), ("mapped", ["mapped.v", "../educational.v"])]:
            qor.invoke(folder, mode+"_compile", ["iverilog", "-g2012", "-gstrict-expr-width",
                       "-s", "tb", "-o", "sim", *files, str(tb)], 30)
            sim = qor.invoke(folder, mode+"_sim", ["vvp", "-N", "sim"], 60)
            if sim.strip() != f"PASS {count}":
                raise qor.Failure(mode+"_incomplete")
        row["vectors"] = count
        proof = qor.invoke(folder, "sat", m14.formal_command(case), 60)
        if not formal_m12.passed(dict(exit_code=0, stdout=proof)):
            raise qor.Failure("missing_sat_proof")
        row.update(status="ok", proof="bounded")
    except qor.Failure as e:
        row["status"] = e.args[0]
        if len(e.args) > 1:
            row["reason"] = e.args[1]
    print(folder.name, row["status"], row.get("reason", ""), flush=True)
    return row


def trial(out, sta, files, case, width, flow, prune_state=False, infer_enables=False):
    sources = {p: files[case["project"]+"/"+p] for p in case["sources"]}
    if width is None:
        return sequential(out, case, flow, sources, prune_state, infer_enables)

    def prepare(folder, top, w):
        n, suffix = wrapper(top, w)
        rtl = b"\n".join(sources.values()).decode() + suffix
        return qor.prepare_rtl(folder, w, {"a": w}, n, rtl, exhaustive=w <= 8)

    row = qor.trial(out, sta, case["top"], width, flow, FLOWS, prepare,
                    slang=True, synthesis_timeout=180)
    if flow == "auto" and row["status"] == "ok":
        log = (out / f"{case['top']}-{width}-{flow}" / "synthesis.log").read_text()
        row["reduction"] = re.search(r"^synth_auto: selected (\w+)", log, re.M)[1]
    return row


def summarize(rows, manifest):
    """Require exactly the scheduled rows. Failures stay in coverage only."""
    expected = list(matrix(manifest))
    corpus.require(len(rows) == len(expected), "incomplete matrix")
    result = {}
    for kind in ("comb", "seq"):
        metrics = qor.METRICS if kind == "comb" else ("area", "synthesis_ms", "peak_rss_kib")
        pairs = []
        counts = [0, 0]
        total = 0
        for i in range(0, len(rows), 2):
            case, width, _ = expected[i]
            if case["kind"] != kind:
                continue
            total += 1
            a, b = rows[i:i+2]
            top = case["top"]
            for j, row in enumerate((a, b)):
                corpus.require((row["family"], row["width"], row["flow"]) ==
                               (top, width, expected[i+j][2]), "wrong case or flow")
                if kind == "seq":
                    corpus.require(row["reset_contract"] == (top in m14.QUALIFY), "reset mismatch")
                if row["status"] != "ok":
                    continue
                counts[j] += 1
                corpus.require(all(math.isfinite(row[k]) and row[k] > 0 for k in metrics),
                               "invalid metric")
                if kind == "comb":
                    count = 2**(width+1) if width <= 8 else width+131
                    corpus.require(row["proof"] == "equivalent" and row["vectors"] == count
                                   and row["adp"] == round(row["area"]*row["delay_ns"], 6),
                                   "invalid combinational evidence")
                else:
                    corpus.require(top in BENCHES and row["proof"] == "bounded"
                                   and row["vectors"] == BENCHES[top][1], "invalid sequential evidence")
            if a["status"] == b["status"] == "ok":
                key = "rtl" if kind == "comb" else "bench"
                corpus.require(a[key] == b[key], "input mismatch")
                pairs.append((a, b))
        group = dict(total=total, native_verified=counts[0], abc_verified=counts[1],
                     paired=len(pairs), metrics={})
        result[kind] = group
        if not pairs:
            continue
        for metric in metrics:
            ratios = [a[metric]/b[metric] for a, b in pairs]
            group["metrics"][metric] = dict(median_ratio=round(median(ratios), 6),
                lower=sum(x < 1 for x in ratios), equal=ratios.count(1), higher=sum(x > 1 for x in ratios))
        if kind == "comb":
            group["met_1ns"] = [sum(pair[j]["delay_ns"] <= 1 for pair in pairs) for j in (0, 1)]
    return result


def finish(out, report, manifest):
    report["summary"] = summarize(report["rows"], manifest)
    (out / "report.json").write_text(json.dumps(report, indent=2)+"\n")
    print(json.dumps(report["summary"], indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("liberty", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--sta", default="sta")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--prune-state", action="store_true", help="run proved state pruning after DCE")
    parser.add_argument("--infer-enables", action="store_true", help="compare mapped enable candidates")
    args = parser.parse_args()
    if run.digest(args.liberty) != qor.LIB_HASH or args.jobs < 1:
        parser.error("expected pinned Nangate library and positive job count")
    manifest, files = corpus.load()
    out = args.output.resolve()
    out.mkdir(parents=True)
    qor.setup_library(out, args.liberty)
    for name in ("educational.lib", "educational.v"):
        shutil.copyfile(LIB / name, out / name)
    sta = str(Path(args.sta).resolve()) if "/" in args.sta else args.sta
    report = dict(liberty=qor.LIB_HASH, jobs=args.jobs, sta=run.output(sta, "-version"),
                  yosys=run.output("yosys", "-V"), cli=run.digest(qor.CLI),
                  iverilog=run.output("iverilog", "-V").splitlines()[0],
                  manifest=run.digest(corpus.MANIFEST), educational=run.digest(out / "educational.lib"),
                  models=run.digest(out / "educational.v"))
    if args.prune_state:
        report["prune_state"] = True
    if args.infer_enables:
        report["infer_enables"] = True
    with ThreadPoolExecutor(args.jobs) as pool:
        tasks = [pool.submit(trial, out, sta, files, *item, args.prune_state, args.infer_enables)
                 for item in matrix(manifest)]
        report["rows"] = [task.result() for task in tasks]
    finish(out, report, manifest)


if __name__ == "__main__":
    main()
