"""P12 paired controls for observable and unobservable register banks."""
import argparse
import json
from pathlib import Path
import re

import corpus
import formal_m12
import m14
import qor
import run

# Change only the parameter that determines whether the state can affect outputs.
WRAPPERS = {
    "arbiter": """module dut(input clk, rst, input [3:0] request, acknowledge,
        output [3:0] grant, output grant_valid, output [1:0] grant_encoded);
    arbiter #(.ARB_TYPE_ROUND_ROBIN(VALUE)) u(.clk(clk),.rst(rst),
        .request(request),.acknowledge(acknowledge),.grant(grant),
        .grant_valid(grant_valid),.grant_encoded(grant_encoded));
endmodule
""",
    "uart_baud": """module dut(input clk, rst, output stb_baud, stb_sample);
    uart_baud #(.CNT_INC(24'dVALUE)) u(.clk(clk),.rst(rst),
        .stb_baud(stb_baud),.stb_sample(stb_sample));
endmodule
""",
}
VALUES = {"arbiter": (0, 1), "uart_baud": (25770, 25771)}


def trial(out, case, files, value, prune):
    top = case["top"]
    folder = out / f"{top}-{value}-{'prune' if prune else 'keep'}"
    folder.mkdir()
    sources = [files[case["project"]+"/"+name] for name in case["sources"]]
    rtl = b"\n".join(sources) + b"\n" + WRAPPERS[top].replace("VALUE", str(value)).encode()
    (folder / "input.sv").write_bytes(rtl)
    script = m14.flow(dict(case, sources=["input.sv"])).replace(f"synth -top {top}", "synth -top dut")
    if prune:
        script = script.replace("dce;", "dce; prune_state;")
    log = qor.invoke(folder, "synthesis", [str(qor.CLI), "-p", script], 60)
    measured = re.search(r"^techmap: .* registers (\d+) area ([.\d]+) proof Equivalent", log, re.M)
    corpus.require(measured and "active mapped proof Equivalent (UNSAT)" in log, "native proof missing")
    depth = m14.DEPTH if top == "arbiter" else formal_m12.WINDOWS[top][0]
    # Independent arbitrary starts. Compare after a common reset at step 1.
    proof = qor.invoke(folder, "sat", ["yosys", "-p",
        "read_verilog -sv input.sv; hierarchy -top dut; proc; flatten; "
        "setattr -unset init w:*; rename dut gold; read_verilog -sv ../educational.v mapped.v; "
        "rename dut gate; proc; miter -equiv -flatten gold gate miter; hierarchy -top miter; "
        "opt; check -assert; select -assert-none a:init; "
        f"sat -verify -prove trigger 0 -seq {depth} -prove-skip 1 -set-at 1 in_rst 1"], 60)
    corpus.require(formal_m12.passed(dict(exit_code=0, stdout=proof)), "bounded proof missing")
    return dict(top=top, value=value, prune=prune, rtl=run.digest(folder/"input.sv"),
                mapped=run.digest(folder/"mapped.v"), registers=int(measured[1]),
                area=float(measured[2]), proof="bounded", depth=depth)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", type=Path, help="fresh real.py --prune-state results")
    out = parser.parse_args().suite.resolve()
    report = json.loads((out / "report.json").read_text())
    manifest, files = corpus.load()
    corpus.require(report["prune_state"] and report["cli"] == run.digest(qor.CLI)
                   and report["manifest"] == run.digest(corpus.MANIFEST)
                   and report["educational"] == run.digest(out / "educational.lib")
                   and report["models"] == run.digest(out / "educational.v")
                   and report["yosys"] == run.output("yosys", "-V"), "inconsistent suite")
    report["controls"] = [trial(out, case, files, value, prune)
                          for case in manifest["cases"] if case["top"] in VALUES
                          for value in VALUES[case["top"]] for prune in (False, True)]
    (out / "state.json").write_text(json.dumps(report, indent=2, allow_nan=False)+"\n")


if __name__ == "__main__":
    main()
