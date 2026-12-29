"""Compare native two-axis Liberty timing to OpenSTA on the same mapped cells."""
import argparse
import json
from pathlib import Path
import re

from characterized import check, LIB_HASH
from compare import CLI
import run


def group(text, name, arg):
    match = re.search(rf"\b{name}\s*\(\s*{arg}\s*\)\s*\{{", text)
    if not match:
        raise ValueError(name)
    depth = 1
    for i in range(match.end(), len(text)):
        depth += (text[i] == "{") - (text[i] == "}")
        if not depth:
            return text[match.start():i+1]
    raise ValueError("unclosed group")


def project(text):
    # Only for the hash-pinned file. Copy original templates, pin functions
    # and complete timing groups, excluding unrelated power and layout data.
    parts = ['library (subset) { delay_model : table_lookup; time_unit : "1ns";',
             'capacitive_load_unit (1, ff);', group(text, "lu_table_template", "Timing_7_7")]
    for name, pins in (("INV_X1", ["A", "ZN"]), ("NAND2_X1", ["A1", "A2", "ZN"])):
        cell = group(text, "cell", name)
        parts += [f"cell ({name}) {{", re.search(r"\barea\s*:[^;]+;", cell)[0]]
        for pin in pins:
            body = group(cell, "pin", pin)
            parts.append(f"pin ({pin}) {{")
            parts.extend(re.findall(r"\b(?:direction|capacitance|rise_capacitance|fall_capacitance|function)\s*:[^;]+;", body))
            for match in re.finditer(r"\btiming\s*\(", body):
                timing = group(body[match.start():], "timing", "")
                parts.append(timing)
            parts.append("}")
        parts.append("}")
    return "\n".join(parts + ["}"])


def trial(out, sta, name, logic, slew, load, full):
    folder = out / f"{name}-{slew}-{load}"
    folder.mkdir()
    (folder / "test.sv").write_text(
        f"module test(input clk,a,b,c, output y); assign y = {logic}; endmodule\n")
    sdc = ["create_clock -name v -period 2 [get_ports clk]"]
    for port in "abc":
        sdc += [f"set_input_delay -clock v 0 [get_ports {port}]",
                f"set_input_transition {slew} [get_ports {port}]"]
    sdc.append("set_output_delay -clock v 0 [get_ports y]")
    (folder / "test.sdc").write_text("\n".join(sdc + [f"set_load {load/1000} [get_ports y]"]))
    library = "-comb ../cells.lib" if full else "../subset.lib"
    log = check(folder, "native", [CLI, "-p",
        f"read_liberty {library}; read_verilog test.sv; synth_auto -sdc test.sdc; "
        "report_timing 1; write_verilog mapped.v"])
    if full and "read_liberty: NangateOpenCellLibrary cells 90" not in log:
        raise ValueError("unexpected combinational library coverage")
    native = float(re.search(r"endpoint y\[0\] arrival ([\d.]+)", log)[1])
    commands = ["read_liberty ../cells.lib", "read_verilog mapped.v", "link_design test",
                *sdc, f"set_load {load} [get_ports y]", "report_checks -path_delay max -digits 9", "exit"]
    def compare(lib):
        commands[0] = f"read_liberty ../{lib}.lib"
        (folder / "sta.tcl").write_text("\n".join(commands) + "\n")
        timing = check(folder, lib, [sta, "-no_init", "-exit", "sta.tcl"])
        return float(re.search(r"^\s*([\d.]+)\s+data arrival time", timing, re.M)[1])
    default = compare("cells")
    reference = compare("zero")
    delta = round(1000 * (native-reference), 6)
    print(name, slew, load, native, reference, delta, "ps")
    row = dict(design=name, slew_ns=slew, load_ff=load, native_ns=native,
                default_wire_ns=default, opensta_ns=reference, difference_ps=delta)
    if full:
        row["gates"] = re.findall(r"^\s*\\(\w+_X\d+)\s+_u\d+", (folder / "mapped.v").read_text(), re.M)
        if not row["gates"]:
            raise ValueError("missing mapped gates")
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("liberty", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--sta", default="sta")
    parser.add_argument("--full", action="store_true", help="import the original library in native combinational mode")
    args = parser.parse_args()
    if run.digest(args.liberty) != LIB_HASH:
        parser.error("expected pinned Nangate library")
    out = args.output.resolve()
    out.mkdir(parents=True)
    (out / "cells.lib").symlink_to(args.liberty.resolve())
    source = args.liberty.read_text()
    if not args.full:
        (out / "subset.lib").write_text(project(source))
    zero, count = re.subn(r"(?m)^[ \t]*default_wire_load\s*:[^;]+;", "", source)
    if count != 1:
        raise ValueError("expected one default wire model")
    (out / "zero.lib").write_text(zero)
    designs = [("inv", "~a"), ("nand", "~(a & b)"), ("chain", "~(~(a & b) & c)")]
    if args.full:
        designs += [("xor", "a ^ b"), ("mux", "c ? b : a"), ("aoi", "~(a | (b & c))")]
    rows = [trial(out, args.sta, name, logic, slew, load, args.full)
            for name, logic in designs
            for slew in (0.02, 0.05, 0.1) for load in (2, 5, 15)]
    report = dict(library=LIB_HASH, sta=run.output(args.sta, "-version"), rows=rows)
    if args.full:
        log = (out / "inv-0.02-2/native.log").read_text()
        report["excluded"] = dict(re.findall(r"^read_liberty: excluded (\w+) \((\w+)\)", log, re.M))
        if len(report["excluded"]) != 45:
            raise ValueError("incomplete exclusion report")
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    if any(abs(row["difference_ps"]) > 0.001 for row in rows):
        raise SystemExit("zero-wire arrival mismatch above 1 fs")


if __name__ == "__main__":
    main()
