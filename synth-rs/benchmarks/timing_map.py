"""Check area and timing covers and Yosys/ABC with one OpenSTA setup."""
import argparse
import json
from pathlib import Path
import re

from characterized import check, LIB_HASH
from compare import CLI
import run

DESIGNS = {
    "nand": "~(a & b)",
    "cascade": "~(~(a & b) & c)",
    "mux": "c ? b : a",
    "xor": "a ^ b",
    "parity": "a ^ b ^ c ^ d",
    "mixed": "((a & b) | (c & d)) ^ (e | f)",
}


def trial(out, sta, name, expr, load):
    folder = out / f"{name}-{load}"
    folder.mkdir()
    ports = "abcdef"
    (folder / "test.sv").write_text(
        f"module test(input clk,a,b,c,d,e,f,output y); assign y = {expr}; endmodule\n")
    sdc = ["create_clock -name v -period 0.05 [get_ports clk]"]
    for port in ports:
        sdc += [f"set_input_delay -clock v 0 [get_ports {port}]",
                f"set_input_transition 0.05 [get_ports {port}]"]
    sdc.append("set_output_delay -clock v 0 [get_ports y]")
    (folder / "test.sdc").write_text("\n".join(sdc + [f"set_load {load/1000} [get_ports y]"]))
    (folder / "abc.constr").write_text(f"set_driving_cell INV_X1\nset_load {load}\n")
    (folder / "tb.v").write_text(f"""
module tb;
  reg clk,a,b,c,d,e,f;
  wire y;
  test dut(clk,a,b,c,d,e,f,y);
  integer i;
  initial for(i=0;i<128;i=i+1) begin
    {{clk,a,b,c,d,e,f}} = i;
    #1;
    if(y !== ({expr})) $fatal(1, "row %d",i);
  end
endmodule
""")
    row = dict(design=name, load_ff=load)
    for mode in ("area", "capped", "timing", "abc"):
        if mode == "abc":
            log = check(folder, mode, ["yosys", "-p",
                "read_verilog test.sv; synth -top test -noabc; "
                "abc -liberty ../cells.lib -constr abc.constr -D 50; "
                "stat -liberty ../cells.lib; write_verilog -noattr -noexpr abc.v"])
            area = float(re.search(r"Chip area for module .*?: ([\d.]+)", log)[1])
        else:
            mapping = "techmap 4; read_sdc test.sdc" if mode == "area" else "techmap 4 -sdc test.sdc"
            if mode == "capped":
                mapping += f" -max-area {row['area']['area']}"
            log = check(folder, mode, [CLI, "-p",
                "read_liberty -comb ../cells.lib; read_verilog test.sv; synth; bitblast; "
                f"const_prop; dce; hashing; aig; balance; rewrite; sweep; {mapping}; "
                f"report_area; report_timing 1; equiv; write_verilog {mode}.v"])
            if "active mapped proof Equivalent (UNSAT)" not in log:
                raise ValueError("missing mapped proof")
            area = float(re.search(r"report_area: .*? total ([\d.]+)", log)[1])
        check(folder, mode + "-compile", ["iverilog", "-g2012", "-s", "tb", "-o", "sim",
                                         "tb.v", mode + ".v", "../models.v"])
        check(folder, mode + "-sim", ["vvp", "sim"])
        script = ["read_liberty ../zero.lib", f"read_verilog {mode}.v", "link_design test",
                  *sdc, f"set_load {load} [get_ports y]", "report_checks -path_delay max -digits 9", "exit"]
        (folder / "sta.tcl").write_text("\n".join(script) + "\n")
        sta_log = check(folder, mode + "-sta", [sta, "-no_init", "-exit", "sta.tcl"])
        arrival = float(re.search(r"^\s*([\d.]+)\s+data arrival time", sta_log, re.M)[1])
        row[mode] = dict(area=area, arrival_ps=round(1000*arrival, 6))
        if mode != "abc":
            native = float(re.search(r"endpoint y\[0\] arrival ([\d.]+)", log)[1])
            row[mode]["native_ps"] = round(1000*native, 6)
    print(row)
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("liberty", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--sta", default="sta")
    args = parser.parse_args()
    if run.digest(args.liberty) != LIB_HASH:
        parser.error("expected pinned Nangate library")
    out = args.output.resolve()
    out.mkdir(parents=True)
    (out / "cells.lib").symlink_to(args.liberty.resolve())
    zero, count = re.subn(r"(?m)^[ \t]*default_wire_load\s*:[^;]+;", "", args.liberty.read_text())
    if count != 1:
        raise ValueError("expected one default wire model")
    (out / "zero.lib").write_text(zero)
    check(out, "models", ["yosys", "-p", "read_liberty -ignore_miss_func -ignore_miss_dir "
                           "-ignore_miss_data_latch cells.lib; write_verilog -noattr models.v"])
    rows = [trial(out, args.sta, name, expr, load)
            for name, expr in DESIGNS.items() for load in (2, 5, 15)]
    report = dict(library=LIB_HASH, sta=run.output(args.sta, "-version"),
                  yosys=run.output("yosys", "-V"), rows=rows)
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    for row in rows:
        if row["capped"]["area"] > row["area"]["area"]:
            raise SystemExit(f"area cap exceeded {row}")
        for mode in ("area", "capped", "timing"):
            if abs(row[mode]["native_ps"] - row[mode]["arrival_ps"]) > 0.001:
                raise SystemExit(f"native arrival mismatch {row}")
            if row[mode]["arrival_ps"] > row["area"]["arrival_ps"] + 0.001:
                raise SystemExit(f"OpenSTA regression {row}")


if __name__ == "__main__":
    main()
